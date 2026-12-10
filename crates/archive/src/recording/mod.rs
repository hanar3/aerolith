//! Caller-driven recording and the minimal Aeron Archive control protocol.

pub(crate) mod control;
mod listing;
mod management;
mod replay;
mod replication;
mod security;

pub use replication::{ReplicationClient, ReplicationCredentials};

pub use replay::{ReplayCounter, ReplayPublicationSpec, ReplayTransport};
pub use security::{Authentication, ControlSecurity};

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::time::{Duration, Instant};

use aerolith_codec::frame::valid_term_length;

use crate::storage::{ArchiveStorage, RecordingId, RecordingSpec, StorageError};
use crate::transport::OfferOutcome;

const NULL: i64 = -1;
const POSITION_COUNTER_TYPE: i32 = 100;
const MAX_MESSAGE: usize = 8 * 1024;
const MAX_PENDING: usize = 16;
const BLOCK_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub struct ImageInfo {
    pub join_position: i64,
    pub initial_term_id: i32,
    pub term_length: u32,
    pub mtu_length: u32,
    pub session_id: i32,
    pub source_identity: String,
}

#[derive(Clone, Copy, Debug)]
pub struct ImageProgress {
    pub position: i64,
    pub active_transports: i32,
}

/// Subscriptions, images, publications and counters are adapter-owned.
/// IDs remain valid until the corresponding remove operation.
pub trait RecordingTransport: ReplayTransport {
    fn drive(&mut self) -> io::Result<usize> {
        Ok(0)
    }

    /// Open a source Archive client without exposing its driver handles.
    fn replication_client(
        &mut self,
        _config: crate::client::ClientConfig,
        _credentials: ReplicationCredentials,
    ) -> Result<Box<dyn ReplicationClient>, crate::client::ClientError> {
        Err(crate::client::ClientError::Protocol(
            "replication transport is unavailable",
        ))
    }

    fn add_destination(&mut self, _subscription: i64, _channel: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn remove_destination(&mut self, _subscription: i64, _channel: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn image_progress(
        &mut self,
        _subscription: i64,
        _image: i64,
    ) -> io::Result<Option<ImageProgress>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Resolve a single locally bound UDP endpoint after asynchronous registration.
    fn subscription_endpoint(&mut self, _subscription: i64) -> io::Result<Option<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn subscribe(&mut self, channel: &str, stream_id: i32) -> io::Result<i64>;
    fn remove_subscription(&mut self, subscription: i64) -> io::Result<()>;

    /// Populate up to the requested number of image IDs. A pending subscription returns false.
    fn images(&mut self, subscription: i64, limit: usize, out: &mut Vec<i64>) -> io::Result<bool>;
    fn image_info(&mut self, subscription: i64, image: i64) -> io::Result<Option<ImageInfo>>;

    /// Poll one complete, assembled control message from a control image.
    fn poll_control(
        &mut self,
        subscription: i64,
        image: i64,
        out: &mut [u8],
    ) -> io::Result<Option<usize>>;

    /// Poll one aligned data block or one padding header. Update the subscriber
    /// position only if the callback returns true. Returns end-of-stream or image
    /// removal only after a poll finds no remaining block.
    fn poll_block(
        &mut self,
        subscription: i64,
        image: i64,
        limit: usize,
        consume: impl FnMut(&[u8]) -> bool,
    ) -> io::Result<BlockPoll>;

    fn publication(&mut self, channel: &str, stream_id: i32) -> io::Result<i64>;
    fn offer(&mut self, publication: i64, message: &[u8]) -> io::Result<OfferOutcome>;
    fn remove_publication(&mut self, publication: i64) -> io::Result<()>;
    fn add_counter(&mut self, type_id: i32, key: &[u8], label: &str) -> io::Result<i64>;
    /// True when the update has reached the driver counter, false while registration is pending.
    fn set_counter(&mut self, counter: i64, position: i64) -> io::Result<bool>;
    fn remove_counter(&mut self, counter: i64) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockPoll {
    Idle,
    Consumed,
    EndOfImage,
}

#[derive(Clone, Debug)]
pub struct RecordingConfig {
    pub control_channel: String,
    pub control_stream_id: i32,
    pub max_recordings: usize,
    pub max_replays: usize,
    pub max_replications: usize,
    pub replication_channel: String,
    pub replication_response_channel: String,
    pub replication_response_stream: i32,
    pub max_control_sessions: usize,
    pub segment_length: u32,
    pub response_timeout: Duration,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            control_channel: "aeron:ipc?term-length=64k".into(),
            control_stream_id: 10,
            max_recordings: 20,
            max_replays: 20,
            max_replications: 4,
            replication_channel: "aeron:ipc".into(),
            replication_response_channel: "aeron:ipc".into(),
            replication_response_stream: 20,
            max_control_sessions: 20,
            segment_length: 128 * 1024 * 1024,
            response_timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Debug)]
pub enum RecordingError {
    Transport(io::Error),
    Storage(StorageError),
}

impl std::fmt::Display for RecordingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(error) => write!(f, "recording transport: {error}"),
            Self::Storage(error) => write!(f, "recording storage: {error}"),
        }
    }
}

impl std::error::Error for RecordingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(error) => Some(error),
            Self::Storage(error) => Some(error),
        }
    }
}

impl From<io::Error> for RecordingError {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}

impl From<StorageError> for RecordingError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

struct Session {
    image: i64,
    publication: i64,
    queue: VecDeque<Vec<u8>>,
    listing: Option<listing::Listing>,
    auth: security::SessionAuth,
    activity: Instant,
    replay_tokens: BTreeMap<i64, (RecordingId, Instant)>,
    blocked_since: Option<Instant>,
    close: bool,
}

struct Subscription {
    session: i64,
    correlation: i64,
    stream_id: i32,
    original: String,
    stripped: String,
    key: String,
    auto_stop: bool,
    extension: Option<RecordingId>,
    announced: bool,
    retiring: bool,
}

struct Recording {
    id: RecordingId,
    counter: i64,
    position: i64,
    announced: bool,
}

#[derive(Clone, Copy)]
struct Completion {
    subscription: i64,
    recording: RecordingId,
    position: i64,
}

/// An Archive duty cycle. The transport and storage stay on the owner thread.
pub struct RecordingArchive<T> {
    transport: T,
    storage: ArchiveStorage,
    config: RecordingConfig,
    security: Box<dyn ControlSecurity>,
    control: i64,
    next_session: i64,
    next_replay: u32,
    next_replication: i64,
    replications: Vec<replication::Replication>,
    replication_images: Vec<i64>,
    replays: Vec<replay::Replay>,
    sessions: BTreeMap<i64, Session>,
    subscriptions: BTreeMap<i64, Subscription>,
    recordings: BTreeMap<(i64, i64), Recording>,
    ignored_images: BTreeSet<(i64, i64)>,
    control_images: Vec<i64>,
    images: Vec<i64>,
    subscription_ids: Vec<i64>,
    started: Vec<Completion>,
    finished: Vec<(i64, i64)>,
    closed_sessions: Vec<i64>,
}

impl<T: RecordingTransport> RecordingArchive<T> {
    pub fn new(
        transport: T,
        storage: ArchiveStorage,
        config: RecordingConfig,
    ) -> Result<Self, RecordingError> {
        Self::with_security(transport, storage, config, security::AllowAll)
    }

    /// Construct an Archive with an application-provided control security policy.
    pub fn with_security(
        mut transport: T,
        storage: ArchiveStorage,
        config: RecordingConfig,
        security: impl ControlSecurity + 'static,
    ) -> Result<Self, RecordingError> {
        if storage.archive_id() < 0
            || config.max_recordings == 0
            || config.max_replays == 0
            || config.max_control_sessions == 0
            || !valid_term_length(config.segment_length)
            || config.response_timeout.is_zero()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid recording configuration",
            )
            .into());
        }
        let control = transport.subscribe(&config.control_channel, config.control_stream_id)?;
        Ok(Self {
            transport,
            storage,
            config,
            security: Box::new(security),
            control,
            next_session: 1,
            next_replay: 1,
            next_replication: 1,
            replications: Vec::new(),
            replication_images: Vec::new(),
            replays: Vec::new(),
            sessions: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            recordings: BTreeMap::new(),
            ignored_images: BTreeSet::new(),
            control_images: Vec::new(),
            images: Vec::new(),
            subscription_ids: Vec::new(),
            started: Vec::new(),
            finished: Vec::new(),
            closed_sessions: Vec::new(),
        })
    }

    /// Runs one pass over current control images and recordings. Never retries within a pass.
    /// A storage or transport error terminates the duty cycle and must be handled by its owner.
    pub fn do_work(&mut self) -> Result<usize, RecordingError> {
        let driver = self.transport.drive()?;
        let requests = self.poll_requests()?;
        let recordings = self.poll_recordings()?;
        let replications = self.poll_replications()?;
        let replays = self.poll_replays()?;
        let listings = self.poll_listings()?;
        let responses = self.flush_responses()?;
        Ok(driver + requests + recordings + replications + replays + listings + responses)
    }

    pub fn shutdown(mut self) -> Result<(), RecordingError> {
        while !self.replications.is_empty() {
            self.finish_replication(self.replications.len() - 1, false, true)?;
        }
        self.stop_all_replays(RecordingId(NULL))?;
        self.storage.close()?;
        for (_, recording) in self.recordings {
            self.transport.remove_counter(recording.counter)?;
        }
        for (id, _) in self.subscriptions {
            self.transport.remove_subscription(id)?;
        }
        for (_, session) in self.sessions {
            self.transport.remove_publication(session.publication)?;
        }
        self.transport.remove_subscription(self.control)?;
        Ok(())
    }

    fn poll_recordings(&mut self) -> Result<usize, RecordingError> {
        let mut work = 0;
        self.subscription_ids.clear();
        self.subscription_ids
            .extend(self.subscriptions.keys().copied());
        for index in 0..self.subscription_ids.len() {
            let id = self.subscription_ids[index];
            self.images.clear();
            let spec = self
                .subscriptions
                .get_mut(&id)
                .expect("registered subscription");
            if spec.retiring {
                continue;
            }
            let ready =
                match self
                    .transport
                    .images(id, self.config.max_recordings, &mut self.images)
                {
                    Ok(ready) => ready,
                    Err(error)
                        if !spec.announced && error.kind() == io::ErrorKind::InvalidInput =>
                    {
                        let (session, correlation) = (spec.session, spec.correlation);
                        self.transport.remove_subscription(id)?;
                        self.subscriptions.remove(&id);
                        self.reply(session, correlation, 0, 1, &error.to_string());
                        work += 1;
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                };
            if ready && !spec.announced {
                spec.announced = true;
                let (session, correlation) = (spec.session, spec.correlation);
                self.reply(session, correlation, id, 0, "");
                work += 1;
            }
            let (extension, owner, correlation) = {
                let spec = &self.subscriptions[&id];
                (spec.extension, spec.session, spec.correlation)
            };
            // Keep an ended image from being restarted while it remains visible to the driver.
            self.ignored_images
                .retain(|&(sub, image)| sub != id || self.images.contains(&image));
            for index in 0..self.images.len() {
                let image = self.images[index];
                if self.storage.active_recording_count() >= self.config.max_recordings
                    || extension.is_some_and(|id| self.storage.recording_position(id).is_some())
                {
                    break;
                }
                if !self.recordings.contains_key(&(id, image))
                    && !self.ignored_images.contains(&(id, image))
                    && let Some(info) = self.transport.image_info(id, image)?
                {
                    work += 1;
                    match self.start_image(id, image, info) {
                        Err(RecordingError::Storage(StorageError::InvalidExtension)) => {
                            self.reply(
                                owner,
                                correlation,
                                9,
                                1,
                                "image geometry or join position does not match recording",
                            );
                            self.transport.remove_subscription(id)?;
                            self.subscriptions.remove(&id);
                            self.ignored_images
                                .retain(|&(subscription, _)| subscription != id);
                            break;
                        }
                        result => result?,
                    }
                }
            }
        }

        self.finished.clear();
        self.started.clear();
        for (&(subscription, image), recording) in &mut self.recordings {
            if !recording.announced {
                if !self
                    .transport
                    .set_counter(recording.counter, recording.position)?
                {
                    continue;
                }
                recording.announced = true;
                self.started.push(Completion {
                    subscription,
                    recording: recording.id,
                    position: recording.position,
                });
                work += 1;
            }
            let mut append = None;
            let poll = self
                .transport
                .poll_block(subscription, image, BLOCK_LIMIT, |bytes| {
                    let result = self.storage.append(recording.id, bytes);
                    let success = result.is_ok();
                    append = Some(result);
                    success
                })?;
            if let Some(result) = append {
                recording.position = result?;
                self.transport
                    .set_counter(recording.counter, recording.position)?;
                work += 1;
            }
            if poll == BlockPoll::EndOfImage {
                self.finished.push((subscription, image));
            }
        }
        for index in 0..self.started.len() {
            let start = self.started[index];
            let signal = if self.subscriptions[&start.subscription].extension.is_some() {
                2
            } else {
                0
            };
            self.signal(&start, signal);
        }
        for index in 0..self.finished.len() {
            let key = self.finished[index];
            if self
                .subscriptions
                .get(&key.0)
                .is_some_and(|entry| entry.auto_stop)
            {
                let completions = self.stop_subscription(key.0)?;
                for completion in completions {
                    self.signal(&completion, 1);
                }
                self.subscriptions.remove(&key.0);
            } else if let Some(completion) = self.finish(key)? {
                self.ignored_images.insert(key);
                self.signal(&completion, 1);
                self.close_retired_subscription(key.0)?;
            }
            work += 1;
        }
        Ok(work)
    }

    fn start_image(
        &mut self,
        subscription: i64,
        image: i64,
        info: ImageInfo,
    ) -> Result<(), RecordingError> {
        let spec = &self.subscriptions[&subscription];
        let stream = RecordingSpec {
            start_position: info.join_position,
            initial_term_id: info.initial_term_id,
            segment_length: self.config.segment_length.max(info.term_length),
            term_length: info.term_length,
            mtu_length: info.mtu_length,
            session_id: info.session_id,
            stream_id: spec.stream_id,
            stripped_channel: spec.stripped.clone(),
            original_channel: spec.original.clone(),
            source_identity: info.source_identity.clone(),
        };
        let id = if let Some(id) = spec.extension {
            self.storage.extend_recording(id, &stream)?;
            id
        } else {
            self.storage.start_recording(stream)?
        };
        let counter = add_position_counter(
            &mut self.transport,
            self.storage.archive_id(),
            id,
            spec.stream_id,
            &spec.stripped,
            &info,
        )?;
        self.recordings.insert(
            (subscription, image),
            Recording {
                id,
                counter,
                position: info.join_position,
                announced: false,
            },
        );
        Ok(())
    }

    fn finish(&mut self, key: (i64, i64)) -> Result<Option<Completion>, RecordingError> {
        let Some(recording) = self.recordings.get(&key) else {
            return Ok(None);
        };
        let position = self.storage.stop_recording(recording.id)?;
        self.transport.remove_counter(recording.counter)?;
        let subscription = key.0;
        let id = recording.id;
        self.recordings.remove(&key);
        Ok(Some(Completion {
            subscription,
            recording: id,
            position,
        }))
    }

    fn close_retired_subscription(&mut self, id: i64) -> Result<(), RecordingError> {
        if self
            .subscriptions
            .get(&id)
            .is_some_and(|entry| entry.retiring)
            && self
                .recordings
                .range((id, i64::MIN)..=(id, i64::MAX))
                .next()
                .is_none()
        {
            self.transport.remove_subscription(id)?;
            self.subscriptions.remove(&id);
            self.ignored_images
                .retain(|&(subscription, _)| subscription != id);
        }
        Ok(())
    }

    fn stop_subscription(&mut self, id: i64) -> Result<Vec<Completion>, RecordingError> {
        let mut completions = Vec::new();
        while let Some((&key, _)) = self
            .recordings
            .range((id, i64::MIN)..=(id, i64::MAX))
            .next()
        {
            if let Some(completion) = self.finish(key)? {
                completions.push(completion);
            }
        }
        self.transport.remove_subscription(id)?;
        self.ignored_images
            .retain(|&(subscription, _)| subscription != id);
        // Keep subscription metadata until the caller has queued the STOP signals.
        Ok(completions)
    }

    /// Reads a descriptor already published by the storage owner.
    pub fn recording(
        &self,
        id: RecordingId,
    ) -> Result<Option<crate::storage::RecordingDescriptor>, StorageError> {
        self.storage.recording(id)
    }
}

fn add_position_counter(
    transport: &mut impl RecordingTransport,
    archive_id: i64,
    id: RecordingId,
    stream_id: i32,
    channel: &str,
    info: &ImageInfo,
) -> io::Result<i64> {
    let identity = info.source_identity.as_bytes();
    let identity = &identity[..identity.len().min(88)];
    let mut key = [0; 112];
    key[..8].copy_from_slice(&id.0.to_le_bytes());
    key[8..12].copy_from_slice(&info.session_id.to_le_bytes());
    key[12..16].copy_from_slice(&(identity.len() as i32).to_le_bytes());
    key[16..16 + identity.len()].copy_from_slice(identity);
    let archive_offset = 16 + identity.len();
    key[archive_offset..archive_offset + 8].copy_from_slice(&archive_id.to_le_bytes());
    let mut label = format!("rec-pos: {} {} {} ", id.0, info.session_id, stream_id);
    let suffix = format!(" - archiveId={}", archive_id);
    let channel_len = channel.len().min(380 - label.len() - suffix.len());
    label.push_str(&channel[..channel_len]);
    label.push_str(&suffix);
    transport.add_counter(POSITION_COUNTER_TYPE, &key[..archive_offset + 8], &label)
}
