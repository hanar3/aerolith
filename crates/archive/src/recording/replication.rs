//! Archive-to-archive replication driven by the destination owner.

use std::time::{Duration, Instant};

use aerolith_codec::{
    Message,
    frame::{FrameHeader, FrameKind, split_frame},
};

use crate::client::{
    ArchiveClient, ClientConfig, ClientError, ClientTransport, Credentials, Event, PositionKind,
    Request,
};
use crate::storage::{ArchiveStorage, RecordingDescriptor, RecordingId, StorageError};

use super::{BlockPoll, MAX_PENDING, NULL, RecordingArchive, RecordingError, RecordingTransport};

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
    Replay,
    Image(Instant),
    Counter { image: i64, since: Instant },
    Copying { image: i64 },
    ConfirmStop,
}

#[derive(Clone, Copy)]
enum Step {
    Idle,
    Work,
    Created,
    Writing,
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
        let live_destination = next_field();
        if !live_destination.is_empty()
            || kind == TAGGED_REPLICATE
            || (modern && (fixed(5) != NULL || fixed(6) != NULL))
        {
            return Err(Failure::invalid(
                "live merge and tagged replication require destination joins",
            ));
        }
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
        if !fixed_channel(&request_channel)
            || !fixed_channel(&channel)
            || !fixed_channel(&response)
            || channel.split_once('?').is_some_and(|(_, query)| {
                query.split('|').any(|part| part.starts_with("session-id="))
            })
        {
            return Err(Failure::invalid(
                "replication requires fixed Aeron channels without a preset replay session",
            ));
        }
        let requested_stop = (modern && fixed(4) != NULL).then(|| fixed(4));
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
                self.prepare(storage, descriptor)
            }
            (Phase::Replay, _) if self.position == self.limit.unwrap_or(i64::MAX) => {
                Ok(Step::Finished {
                    synced: self.source_stop() == Some(self.position),
                })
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
                self.subscription = Some(transport.subscribe(&replay, stream)?);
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
            (Phase::Copying { image }, _) => self.copy(transport, storage, image),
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
        storage: &mut ArchiveStorage,
        descriptor: RecordingDescriptor,
    ) -> Result<Step, Failure> {
        let source = &descriptor.stream;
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
        if limit != Some(position) {
            let replay_channel = self
                .requested_session
                .map(|id| session_channel(&self.channel, id));
            self.client.begin(
                Request::Replay {
                    id: self.source,
                    position,
                    length: limit.map_or(NULL, |stop| stop - position),
                    channel: replay_channel.as_deref().unwrap_or(&self.channel),
                    stream: source.stream_id,
                    counter: None,
                },
                self.file_io_limit,
            )?;
        }
        self.descriptor = Some(descriptor);
        Ok(if created { Step::Created } else { Step::Work })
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
            if self.source_stop().is_some() {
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

fn fixed_channel(channel: &str) -> bool {
    let (media, query) = channel.split_once('?').unwrap_or((channel, ""));
    matches!(media, "aeron:ipc" | "aeron:udp")
        && !query
            .split('|')
            .filter_map(|parameter| parameter.split_once('='))
            .any(|(key, value)| {
                key == "control-mode"
                    || (matches!(key, "endpoint" | "control") && value.ends_with(":0"))
            })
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
