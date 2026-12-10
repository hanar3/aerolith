//! Archive-to-archive replication driven by the destination owner.

use std::time::{Duration, Instant};

use aerolith_codec::{
    Message,
    frame::{FrameHeader, FrameKind, split_frame},
};

use crate::client::{
    ArchiveClient, ClientConfig, ClientError, ClientTransport, Credentials, Event, PositionKind,
    Request, ResponseReplay,
    subscription::{merge_replay_channel, parameter, udp_destination},
};
use crate::storage::{ArchiveStorage, RecordingDescriptor, RecordingId, StorageError};

use super::{
    BlockPoll, MAX_PENDING, NULL, Recording, RecordingArchive, RecordingError, RecordingTransport,
    Subscription,
    control::{channel_details, response_mode},
};

pub(super) const REPLICATE: u16 = 50;
pub(super) const STOP_REPLICATION: u16 = 51;
pub(super) const TAGGED_REPLICATE: u16 = 62;
pub(super) const REPLICATE_2: u16 = 66;

const UNKNOWN_REPLICATION: i64 = 12;
const CONNECTION_FAILURE: i64 = 14;
const INVALID_POSITION: i64 = 16;
const BLOCK_LIMIT: usize = 1024 * 1024;

/// A remote Archive control session. The transport adapter constructs it on the archive owner.
pub trait ReplicationClient {
    fn begin(
        &mut self,
        request: Request<'_>,
        file_io_limit: Option<i32>,
    ) -> Result<i64, ClientError>;
    fn poll(&mut self) -> Result<Option<Event>, ClientError>;
    fn begin_close(&mut self) -> Result<(), ClientError>;
    fn begin_response_replay(&mut self, _: ResponseReplay<'_>) -> Result<i64, ClientError> {
        Err(ClientError::Protocol("response replay unavailable"))
    }
}

impl<T: ClientTransport, C: Credentials> ReplicationClient for ArchiveClient<T, C> {
    fn begin(
        &mut self,
        request: Request<'_>,
        file_io_limit: Option<i32>,
    ) -> Result<i64, ClientError> {
        self.begin_with_file_io_limit(request, file_io_limit)
    }

    fn poll(&mut self) -> Result<Option<Event>, ClientError> {
        ArchiveClient::poll(self)
    }

    fn begin_close(&mut self) -> Result<(), ClientError> {
        ArchiveClient::begin_close(self)
    }

    fn begin_response_replay(&mut self, replay: ResponseReplay<'_>) -> Result<i64, ClientError> {
        ArchiveClient::begin_response_replay(self, replay)
    }
}

/// The replication request supplies one credential value for connect and challenge.
pub struct ReplicationCredentials(pub Vec<u8>);

impl Credentials for ReplicationCredentials {
    fn initial(&mut self) -> &[u8] {
        &self.0
    }

    fn challenge(&mut self, _: &[u8]) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Connecting,
    Descriptor,
    Prepare(Instant),
    Token,
    Replay,
    Image(Instant),
    Counter { image: i64, since: Instant },
    Copying { image: i64 },
    LivePosition { image: i64 },
    ConfirmStop,
}

#[derive(Clone, Copy)]
enum Step {
    Idle,
    Work,
    Created,
    Writing,
    Merged { image: i64 },
    Finished { synced: bool },
}

struct Failure {
    code: i64,
    message: String,
}

impl Failure {
    fn connection(error: impl std::fmt::Display) -> Self {
        Self {
            code: CONNECTION_FAILURE,
            message: error.to_string(),
        }
    }

    fn invalid(message: &str) -> Self {
        Self {
            code: INVALID_POSITION,
            message: message.into(),
        }
    }
}

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        Self {
            code: 0,
            message: error.to_string(),
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::connection(error)
    }
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        Self::connection(error)
    }
}

pub(super) struct Replication {
    id: i64,
    owner: i64,
    source: RecordingId,
    destination: Option<RecordingId>,
    requested_stop: Option<i64>,
    requested_session: Option<i32>,
    file_io_limit: Option<i32>,
    channel: String,
    subscription_channel: Option<String>,
    replay_destination: Option<String>,
    live_destination: Option<String>,
    tags: Option<(i64, i64)>,
    replay_added: bool,
    live_added: bool,
    next_position_check: Instant,
    timeout: Duration,
    client: Box<dyn ReplicationClient>,
    phase: Phase,
    descriptor: Option<RecordingDescriptor>,
    position: i64,
    limit: Option<i64>,
    replay: Option<i64>,
    subscription: Option<i64>,
    counter: Option<i64>,
    writing: bool,
}

impl Replication {
    pub(super) fn targets(&self, recording: RecordingId) -> bool {
        self.destination == Some(recording)
    }
}

impl<T: RecordingTransport> RecordingArchive<T> {
    pub(super) fn start_replication(
        &mut self,
        owner: i64,
        correlation: i64,
        message: &Message<'_>,
    ) -> Result<(), RecordingError> {
        if self.replications.len() >= self.config.max_replications {
            self.reply(
                owner,
                correlation,
                0,
                1,
                "max concurrent replications reached",
            );
            return Ok(());
        }
        let id = self.next_replication;
        let Some(next) = id.checked_add(1) else {
            self.reply(owner, correlation, 0, 1, "replication ID exhausted");
            return Ok(());
        };
        match self.replication_request(id, owner, message) {
            Ok(replication) => {
                self.next_replication = next;
                self.replications.push(replication);
                self.reply(owner, correlation, id, 0, "");
            }
            Err(error) => self.reply(owner, correlation, error.code, 1, &error.message),
        }
        Ok(())
    }

    fn replication_request(
        &mut self,
        id: i64,
        owner: i64,
        message: &Message<'_>,
    ) -> Result<Replication, Failure> {
        let kind = message.header().template_id;
        let fixed = |index| message.fixed(index).unwrap_or(NULL);
        let modern = kind == REPLICATE_2;
        let source = RecordingId(fixed(2));
        let destination = (fixed(3) != NULL).then(|| RecordingId(fixed(3)));
        if let Some(destination) = destination {
            if self.storage.recording(destination)?.is_none() {
                return Err(Failure {
                    code: 5,
                    message: "unknown destination recording".into(),
                });
            }
            if self.storage.recording_position(destination).is_some()
                || self
                    .replications
                    .iter()
                    .any(|entry| entry.targets(destination))
                || self
                    .subscriptions
                    .values()
                    .any(|entry| entry.extension == Some(destination) && !entry.retiring)
            {
                return Err(Failure {
                    code: 2,
                    message: "destination recording is in use".into(),
                });
            }
        }
        let mut variable = message.variable();
        let mut next_field = || variable.next().flatten().unwrap_or_default();
        let request_channel = parse_channel(next_field())?;
        let live_destination = parse_channel(next_field())?;
        let live_destination = (!live_destination.is_empty()).then_some(live_destination);
        let tags = match kind {
            TAGGED_REPLICATE => (fixed(4), fixed(5)),
            REPLICATE_2 => (fixed(5), fixed(6)),
            _ => (NULL, NULL),
        };
        let tags = (tags.0 != NULL || tags.1 != NULL).then_some({
            (
                if tags.0 == NULL { id } else { tags.0 },
                if tags.1 == NULL { id } else { tags.1 },
            )
        });
        let mut channel = if modern {
            parse_channel(next_field())?
        } else {
            String::new()
        };
        if channel.is_empty() {
            channel.clone_from(&self.config.replication_channel);
        }
        let credentials = if modern {
            next_field().to_vec()
        } else {
            Vec::new()
        };
        let mut response = if modern {
            parse_channel(next_field())?
        } else {
            String::new()
        };
        if response.is_empty() {
            response.clone_from(&self.config.replication_response_channel);
        }
        let requested_stop = (modern && fixed(4) != NULL).then(|| fixed(4));
        if !aeron_channel(&request_channel)
            || !aeron_channel(&response)
            || !aeron_channel(&channel)
            || field(&channel, "session-id").is_some()
            || ((tags.is_some() || live_destination.is_some())
                && (!channel.starts_with("aeron:udp?")
                    || field(&channel, "endpoint").is_none()
                    || field(&channel, "control-mode").is_some()))
            || live_destination
                .as_deref()
                .is_some_and(|live| !udp_destination(live))
            || (live_destination.is_some() && requested_stop.is_some())
        {
            return Err(Failure::invalid(
                "invalid replication channel, tags or live merge limit",
            ));
        }
        if requested_stop.is_some_and(|stop| stop < 0 || stop % 32 != 0) || source.0 < 0 {
            return Err(Failure::invalid(
                "invalid source ID or replication stop position",
            ));
        }
        let request_stream = fixed(if modern {
            7
        } else if kind == TAGGED_REPLICATE {
            6
        } else {
            4
        }) as i32;
        let client = self.transport.replication_client(
            ClientConfig {
                request_channel,
                request_stream,
                response_channel: response,
                response_stream: self.config.replication_response_stream,
                timeout: self.config.response_timeout,
            },
            ReplicationCredentials(credentials),
        )?;
        let requested_session = (modern && fixed(9) != NULL && fixed(9) != i64::from(i32::MIN))
            .then(|| fixed(9) as i32);
        Ok(Replication {
            id,
            owner,
            source,
            destination,
            requested_stop,
            requested_session,
            file_io_limit: (modern && fixed(8) > 0).then(|| fixed(8) as i32),
            channel,
            subscription_channel: None,
            replay_destination: None,
            live_destination,
            tags,
            replay_added: false,
            live_added: false,
            next_position_check: Instant::now(),
            timeout: self.config.response_timeout,
            client,
            phase: Phase::Connecting,
            descriptor: None,
            position: NULL,
            limit: None,
            replay: None,
            subscription: None,
            counter: None,
            writing: false,
        })
    }

    pub(super) fn stop_replication(
        &mut self,
        owner: i64,
        correlation: i64,
        id: i64,
    ) -> Result<(), RecordingError> {
        if let Some(index) = self.replications.iter().position(|entry| entry.id == id) {
            self.reply(owner, correlation, NULL, 0, "");
            self.finish_replication(index, false, true)?;
        } else {
            self.reply(
                owner,
                correlation,
                UNKNOWN_REPLICATION,
                1,
                "unknown replication ID",
            );
        }
        Ok(())
    }

    pub(super) fn finish_replication(
        &mut self,
        index: usize,
        synced: bool,
        cancel: bool,
    ) -> Result<(), RecordingError> {
        let mut entry = self.replications.swap_remove(index);
        let stop = if entry.writing {
            self.storage
                .stop_recording(entry.destination.expect("replication writer"))
                .map(|_| ())
        } else {
            Ok(())
        };
        let remove = entry
            .subscription
            .map(|subscription| self.transport.remove_subscription(subscription))
            .transpose();
        let remove_counter = entry
            .counter
            .map(|counter| self.transport.remove_counter(counter))
            .transpose();
        if cancel && let Some(replay) = entry.replay {
            if entry
                .client
                .begin(Request::StopReplay { replay }, None)
                .is_ok()
            {
                let _ = entry.client.poll();
            }
        } else if entry.client.begin_close().is_ok() {
            let _ = entry.client.poll();
        }
        if let Err(error) = &stop {
            self.reply(entry.owner, entry.id, 0, 1, &error.to_string());
        } else if synced {
            self.replication_signal(&entry, entry.position, 5);
        }
        if entry.writing && stop.is_ok() {
            self.replication_signal(&entry, entry.position, 1);
        }
        self.replication_signal(&entry, NULL, 7);
        remove?;
        remove_counter?;
        Ok(())
    }

    pub(super) fn poll_replications(&mut self) -> Result<usize, RecordingError> {
        let mut work = 0;
        for index in (0..self.replications.len()).rev() {
            let entry = &mut self.replications[index];
            if self
                .sessions
                .get(&entry.owner)
                .is_none_or(|session| session.close)
            {
                self.finish_replication(index, false, true)?;
                work += 1;
                continue;
            }
            if self.sessions[&entry.owner].queue.len() > MAX_PENDING - 3 {
                continue;
            }
            let result = entry.step(
                &mut self.transport,
                &mut self.storage,
                &mut self.replication_images,
                self.config.max_recordings,
            );
            let position = entry.position;
            match result {
                Ok(Step::Idle) => continue,
                Ok(Step::Work) => {}
                Ok(Step::Created) => self.replication_event(index, position, 3),
                Ok(Step::Writing) => self.replication_event(index, position, 2),
                Ok(Step::Merged { image }) => self.handoff_replication(index, image)?,
                Ok(Step::Finished { synced }) => self.finish_replication(index, synced, false)?,
                Err(error) => {
                    let (owner, id) = (entry.owner, entry.id);
                    self.reply(owner, id, error.code, 1, &error.message);
                    self.finish_replication(index, false, true)?;
                }
            }
            work += 1;
        }
        Ok(work)
    }

    fn handoff_replication(&mut self, index: usize, image: i64) -> Result<(), RecordingError> {
        let entry = &mut self.replications[index];
        let subscription = entry.subscription.expect("merged subscription");
        let channel = entry
            .subscription_channel
            .take()
            .expect("manual subscription channel");
        let stream = entry
            .descriptor
            .as_ref()
            .expect("source descriptor")
            .stream
            .stream_id;
        let (stripped, key) = channel_details(&channel, stream).expect("validated manual channel");
        self.subscriptions.insert(
            subscription,
            Subscription {
                session: entry.owner,
                correlation: entry.id,
                stream_id: stream,
                original: channel,
                stripped,
                key,
                auto_stop: true,
                extension: entry.destination,
                announced: true,
                retiring: false,
            },
        );
        self.recordings.insert(
            (subscription, image),
            Recording {
                id: entry.destination.expect("merged recording"),
                counter: entry.counter.take().expect("merged recording counter"),
                position: entry.position,
                announced: true,
            },
        );
        entry.writing = false;
        let position = entry.position;
        self.replication_event(index, position, 4);
        self.replications[index].subscription.take();
        self.finish_replication(index, false, true)
    }

    fn replication_event(&mut self, index: usize, position: i64, signal: i64) {
        let entry = &self.replications[index];
        self.send_recording_signal(
            entry.owner,
            entry.id,
            entry.destination.map_or(NULL, |id| id.0),
            entry.subscription.unwrap_or(NULL),
            position,
            signal,
        );
    }

    fn replication_signal(&mut self, entry: &Replication, position: i64, signal: i64) {
        self.send_recording_signal(
            entry.owner,
            entry.id,
            entry.destination.map_or(NULL, |id| id.0),
            entry.subscription.unwrap_or(NULL),
            position,
            signal,
        );
    }
}

impl Replication {
    fn step(
        &mut self,
        transport: &mut impl RecordingTransport,
        storage: &mut ArchiveStorage,
        images: &mut Vec<i64>,
        max_recordings: usize,
    ) -> Result<Step, Failure> {
        let event = self.client.poll()?;
        if let Some(Event::Rejected(rejection)) = &event {
            return Err(Failure {
                code: rejection.code,
                message: rejection.message.clone(),
            });
        }
        match (self.phase, event) {
            (Phase::Connecting, Some(Event::Connected { .. })) => {
                self.client
                    .begin(Request::ListRecording { id: self.source }, None)?;
                self.phase = Phase::Descriptor;
                Ok(Step::Work)
            }
            (Phase::Descriptor, Some(Event::ListingEnd { .. })) => Err(Failure {
                code: 5,
                message: "unknown source recording".into(),
            }),
            (Phase::Descriptor, Some(Event::Recording { descriptor, .. })) => {
                self.prepare(transport, storage, descriptor)
            }
            (Phase::Replay, _) if self.position == self.limit.unwrap_or(i64::MAX) => {
                Ok(Step::Finished {
                    synced: self.source_stop() == Some(self.position),
                })
            }
            (Phase::Prepare(started), _) => self.prepare_replay(transport, started),
            (Phase::Token, Some(Event::Response { relevant_id, .. })) => {
                self.client.begin_response_replay(ResponseReplay {
                    id: self.source,
                    position: self.position,
                    length: self.replay_length(),
                    stream: self.source_stream(),
                    channel: &self.channel,
                    subscription: self.subscription.expect("response subscription"),
                    token: relevant_id,
                    file_io_limit: self.file_io_limit,
                })?;
                self.phase = Phase::Replay;
                Ok(Step::Work)
            }
            (Phase::Replay, Some(Event::Response { relevant_id, .. })) => {
                let replay = session_channel(&self.channel, relevant_id as i32);
                let stream = self
                    .descriptor
                    .as_ref()
                    .expect("source descriptor")
                    .stream
                    .stream_id;
                self.replay = Some(relevant_id);
                if self.subscription.is_none() {
                    self.subscription = Some(transport.subscribe(&replay, stream)?);
                }
                self.phase = Phase::Image(Instant::now());
                Ok(Step::Work)
            }
            (Phase::Image(started), _) => {
                let subscription = self.subscription.expect("replication subscription");
                images.clear();
                transport.images(subscription, 1, images)?;
                if let Some(&image) = images.first()
                    && let Some(info) = transport.image_info(subscription, image)?
                {
                    let mut stream = self
                        .descriptor
                        .as_ref()
                        .expect("source descriptor")
                        .stream
                        .clone();
                    if info.join_position != self.position
                        || info.initial_term_id != stream.initial_term_id
                        || info.term_length != stream.term_length
                        || info.mtu_length != stream.mtu_length
                        || Some(info.session_id) != self.replay.map(|id| id as i32)
                    {
                        return Err(Failure::invalid(
                            "source replay image geometry or position does not match",
                        ));
                    }
                    if storage.active_recording_count() >= max_recordings {
                        return Err(Failure {
                            code: 8,
                            message: "max concurrent recordings reached".into(),
                        });
                    }
                    stream.start_position = self.position;
                    stream.session_id = info.session_id;
                    storage.extend_recording(
                        self.destination.expect("destination descriptor"),
                        &stream,
                    )?;
                    self.writing = true;
                    self.counter = Some(super::add_position_counter(
                        transport,
                        storage.archive_id(),
                        self.destination.expect("destination descriptor"),
                        stream.stream_id,
                        &self.channel,
                        &info,
                    )?);
                    self.phase = Phase::Counter {
                        image,
                        since: Instant::now(),
                    };
                    return Ok(Step::Work);
                }
                if started.elapsed() >= self.timeout {
                    return Err(Failure::connection("source replay image did not connect"));
                }
                Ok(Step::Idle)
            }
            (Phase::Counter { image, since }, _) => {
                if transport.set_counter(self.counter.expect("recording counter"), self.position)? {
                    self.phase = Phase::Copying { image };
                    Ok(Step::Writing)
                } else if since.elapsed() >= self.timeout {
                    Err(Failure::connection(
                        "replication recording counter did not register",
                    ))
                } else {
                    Ok(Step::Idle)
                }
            }
            (Phase::Copying { image }, _) => {
                let step = self.copy(transport, storage, image)?;
                if self.live_destination.is_some()
                    && matches!(self.phase, Phase::Copying { .. })
                    && Instant::now() >= self.next_position_check
                {
                    self.client.begin(
                        Request::RecordingPosition {
                            id: self.source,
                            kind: PositionKind::Active,
                        },
                        None,
                    )?;
                    self.phase = Phase::LivePosition { image };
                    return Ok(Step::Work);
                }
                Ok(step)
            }
            (Phase::LivePosition { image }, Some(Event::Response { relevant_id, .. })) => {
                self.phase = Phase::Copying { image };
                self.next_position_check = Instant::now() + Duration::from_millis(10);
                self.try_join(transport, image, relevant_id)
            }
            (Phase::LivePosition { image }, _) => self.copy(transport, storage, image),
            (Phase::ConfirmStop, Some(Event::Response { relevant_id, .. })) => {
                if relevant_id == self.position {
                    Ok(Step::Finished { synced: true })
                } else {
                    Err(Failure::connection(
                        "source replay ended before the confirmed stop",
                    ))
                }
            }
            _ => Ok(Step::Idle),
        }
    }

    fn source_stop(&self) -> Option<i64> {
        self.descriptor.as_ref()?.stop_position
    }

    fn prepare(
        &mut self,
        transport: &mut impl RecordingTransport,
        storage: &mut ArchiveStorage,
        descriptor: RecordingDescriptor,
    ) -> Result<Step, Failure> {
        let source = &descriptor.stream;
        if self.live_destination.is_some() && descriptor.stop_position.is_some() {
            return Err(Failure::invalid(
                "live merge requires an active source recording",
            ));
        }
        if self
            .file_io_limit
            .is_some_and(|limit| limit < source.mtu_length as i32)
        {
            return Err(Failure {
                code: 0,
                message: "replication file I/O limit is less than the recording MTU".into(),
            });
        }
        let mut created = false;
        let position = if let Some(id) = self.destination {
            let destination = storage
                .recording(id)?
                .ok_or(StorageError::UnknownRecording(id))?;
            let stream = &destination.stream;
            if stream.stream_id != source.stream_id
                || stream.initial_term_id != source.initial_term_id
                || stream.term_length != source.term_length
                || stream.mtu_length != source.mtu_length
                || stream.segment_length != source.segment_length
            {
                return Err(Failure::invalid(
                    "destination recording geometry does not match source",
                ));
            }
            destination
                .stop_position
                .ok_or(StorageError::RecordingActive(id))?
        } else {
            source.start_position
        };
        let limit = match (descriptor.stop_position, self.requested_stop) {
            (Some(source), Some(requested)) => Some(source.min(requested)),
            (source, requested) => source.or(requested),
        };
        if position < source.start_position || limit.is_some_and(|limit| limit < position) {
            return Err(Failure::invalid(
                "destination position is outside the source replication range",
            ));
        }
        if self.destination.is_none() {
            self.destination = Some(storage.prepare_replica(&descriptor)?);
            created = true;
        }
        self.position = position;
        self.limit = limit;
        self.phase = Phase::Replay;
        self.descriptor = Some(descriptor);
        if limit != Some(position) {
            let multiple = self.tags.is_some() || self.live_destination.is_some();
            let wildcard =
                field(&self.channel, "endpoint").is_some_and(|endpoint| endpoint.ends_with(":0"));
            let response = response_mode(&self.channel);
            if multiple || wildcard || response {
                let channel = if multiple {
                    let mut channel = format!(
                        "aeron:udp?control-mode=manual|session-id={}",
                        self.replay_session()
                    );
                    if let Some((channel_tag, subscription_tag)) = self.tags {
                        channel = parameter(
                            &channel,
                            "tags",
                            &format!("{channel_tag},{subscription_tag}"),
                        );
                    }
                    let endpoint =
                        field(&self.channel, "endpoint").expect("validated replay endpoint");
                    self.replay_destination = Some(format!("aeron:udp?endpoint={endpoint}"));
                    channel
                } else if response {
                    self.channel.clone()
                } else {
                    session_channel(&self.channel, self.replay_session())
                };
                self.subscription = Some(transport.subscribe(&channel, self.source_stream())?);
                self.subscription_channel = Some(channel);
                self.phase = Phase::Prepare(Instant::now());
            } else {
                let channel = self.requested_session.map_or_else(
                    || self.channel.clone(),
                    |id| session_channel(&self.channel, id),
                );
                self.begin_replay(&channel)?;
            }
        }
        Ok(if created { Step::Created } else { Step::Work })
    }

    fn source_stream(&self) -> i32 {
        self.descriptor
            .as_ref()
            .expect("source descriptor")
            .stream
            .stream_id
    }

    fn replay_session(&self) -> i32 {
        let original = self
            .descriptor
            .as_ref()
            .expect("source descriptor")
            .stream
            .session_id;
        if self.live_destination.is_some() {
            original
        } else {
            self.requested_session.unwrap_or(original)
        }
    }

    fn replay_length(&self) -> i64 {
        self.limit.map_or(NULL, |stop| stop - self.position)
    }

    fn begin_replay(&mut self, channel: &str) -> Result<(), Failure> {
        self.client.begin(
            Request::Replay {
                id: self.source,
                position: self.position,
                length: self.replay_length(),
                channel,
                stream: self.source_stream(),
                counter: None,
            },
            self.file_io_limit,
        )?;
        self.phase = Phase::Replay;
        Ok(())
    }

    fn prepare_replay(
        &mut self,
        transport: &mut impl RecordingTransport,
        started: Instant,
    ) -> Result<Step, Failure> {
        if started.elapsed() >= self.timeout {
            return Err(Failure::connection(
                "replication subscription did not register",
            ));
        }
        let subscription = self.subscription.expect("early replay subscription");
        if let Some(destination) = &self.replay_destination
            && !self.replay_added
        {
            match transport.add_destination(subscription, destination) {
                Ok(()) => self.replay_added = true,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    return Ok(Step::Idle);
                }
                Err(error) => return Err(error.into()),
            }
        }
        if response_mode(&self.channel) {
            self.client
                .begin(Request::ReplayToken { id: self.source }, None)?;
            self.phase = Phase::Token;
        } else {
            let mut channel = self.channel.clone();
            if field(&channel, "endpoint").is_some_and(|endpoint| endpoint.ends_with(":0")) {
                let Some(endpoint) = transport.subscription_endpoint(subscription)? else {
                    return Ok(Step::Idle);
                };
                channel = parameter(&channel, "endpoint", &endpoint);
            }
            let channel = if self.live_destination.is_some() {
                merge_replay_channel(&channel, self.replay_session())
            } else {
                session_channel(&channel, self.replay_session())
            };
            self.begin_replay(&channel)?;
        }
        Ok(Step::Work)
    }

    fn try_join(
        &mut self,
        transport: &mut impl RecordingTransport,
        image: i64,
        target: i64,
    ) -> Result<Step, Failure> {
        if target < 0 {
            return Err(Failure::invalid(
                "live merge requires an active source recording",
            ));
        }
        let subscription = self.subscription.expect("manual subscription");
        let progress = transport
            .image_progress(subscription, image)?
            .ok_or_else(|| Failure::connection("live merge replay image closed"))?;
        let lag = target.saturating_sub(progress.position);
        if !self.live_added {
            let term_length = self
                .descriptor
                .as_ref()
                .expect("source descriptor")
                .stream
                .term_length;
            if lag <= i64::from(term_length / 4).min(32 * 1024 * 1024) {
                transport.add_destination(
                    subscription,
                    self.live_destination.as_deref().expect("live destination"),
                )?;
                self.live_added = true;
            }
        } else if lag <= 0 && progress.active_transports >= 2 {
            transport.remove_destination(
                subscription,
                self.replay_destination
                    .as_deref()
                    .expect("replay destination"),
            )?;
            return Ok(Step::Merged { image });
        }
        Ok(Step::Work)
    }

    fn copy(
        &mut self,
        transport: &mut impl RecordingTransport,
        storage: &mut ArchiveStorage,
        image: i64,
    ) -> Result<Step, Failure> {
        let mut outcome = None;
        let subscription = self.subscription.expect("replication subscription");
        let destination = self.destination.expect("destination writer");
        let poll = transport.poll_block(subscription, image, BLOCK_LIMIT, |block| {
            let result = (|| {
                let (prefix, crossed) = bounded_prefix(block, self.position, self.limit)?;
                if !prefix.is_empty() {
                    self.position = storage.append(destination, prefix)?;
                }
                if crossed {
                    return Err(Failure::invalid(
                        "replication stop is inside a replay frame",
                    ));
                }
                Ok(())
            })();
            let consumed = result.is_ok();
            outcome = Some(result);
            consumed
        })?;
        if let Some(result) = outcome {
            result?;
            transport.set_counter(self.counter.expect("recording counter"), self.position)?;
        }
        if self.limit == Some(self.position) {
            return Ok(Step::Finished {
                synced: self.source_stop() == Some(self.position),
            });
        }
        if poll == BlockPoll::EndOfImage {
            if self.source_stop().is_some() || matches!(self.phase, Phase::LivePosition { .. }) {
                return Err(Failure::connection(
                    "source replay ended before the requested position",
                ));
            }
            self.client.begin(
                Request::RecordingPosition {
                    id: self.source,
                    kind: PositionKind::Stop,
                },
                None,
            )?;
            self.phase = Phase::ConfirmStop;
            return Ok(Step::Work);
        }
        Ok(if poll == BlockPoll::Consumed {
            Step::Work
        } else {
            Step::Idle
        })
    }
}

fn parse_channel(bytes: &[u8]) -> Result<String, Failure> {
    if !bytes.is_ascii() || bytes.contains(&0) {
        return Err(Failure::invalid("invalid replication channel text"));
    }
    Ok(std::str::from_utf8(bytes).expect("ASCII channel").into())
}

fn aeron_channel(channel: &str) -> bool {
    matches!(channel.split('?').next(), Some("aeron:ipc" | "aeron:udp"))
}

fn field<'a>(channel: &'a str, key: &str) -> Option<&'a str> {
    channel
        .split_once('?')?
        .1
        .split('|')
        .filter_map(|part| part.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
}

fn session_channel(channel: &str, session: i32) -> String {
    let channel = channel.trim_end_matches(['?', '|']);
    let separator = if channel.contains('?') { '|' } else { '?' };
    format!("{channel}{separator}session-id={session}")
}

fn bounded_prefix(
    block: &[u8],
    position: i64,
    limit: Option<i64>,
) -> Result<(&[u8], bool), Failure> {
    let Some(limit) = limit else {
        return Ok((block, false));
    };
    let header = FrameHeader::read(block).map_err(StorageError::from)?;
    if header.kind == FrameKind::Padding {
        let length = header.aligned_length().map_err(StorageError::from)? as i64;
        return if length <= limit - position {
            Ok((block, false))
        } else {
            Ok((&[], true))
        };
    }
    let mut remaining = block;
    let mut position = position;
    while !remaining.is_empty() {
        let (_, frame, tail) = split_frame(remaining).map_err(StorageError::from)?;
        if frame.len() as i64 > limit - position {
            return Ok((&block[..block.len() - remaining.len()], position != limit));
        }
        position += frame.len() as i64;
        remaining = tail;
    }
    Ok((block, false))
}
