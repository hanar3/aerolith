use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::Instant;

use aerolith_codec::{ARCHIVE_SCHEMA_ID, CodecError, Message, encode, template};

use crate::storage::RecordingId;
use crate::transport::OfferOutcome;

use super::{
    Completion, MAX_MESSAGE, MAX_PENDING, NULL, RecordingArchive, RecordingError,
    RecordingTransport, Session, Subscription,
};

const CONTROL_RESPONSE: u16 = 1;
const CLOSE_SESSION: u16 = 3;
const START_RECORDING: u16 = 4;
const STOP_RECORDING: u16 = 5;
const REPLAY: u16 = 6;
const STOP_REPLAY: u16 = 7;
const BOUNDED_REPLAY: u16 = 18;
const STOP_ALL_REPLAYS: u16 = 19;
const RECORDING_POSITION: u16 = 12;
const STOP_SUBSCRIPTION: u16 = 14;
const STOP_POSITION: u16 = 15;
const RECORDING_SIGNAL: u16 = 24;
const START_POSITION: u16 = 52;
const AUTH_CONNECT: u16 = 58;
const KEEP_ALIVE: u16 = 61;
const START_RECORDING_2: u16 = 63;
const MAX_RECORDED_POSITION: u16 = 67;
const ARCHIVE_ID: u16 = 68;

const PROTOCOL_VERSION: i64 = (1 << 16) | (12 << 8);
const UNKNOWN_RECORDING: i64 = 5;
const ACTIVE_SUBSCRIPTION: i64 = 3;
const UNKNOWN_SUBSCRIPTION: i64 = 4;
const MAX_RECORDINGS: i64 = 8;

impl<T: RecordingTransport> RecordingArchive<T> {
    pub(super) fn poll_requests(&mut self) -> Result<usize, RecordingError> {
        self.control_images.clear();
        self.transport.images(
            self.control,
            self.config.max_control_sessions,
            &mut self.control_images,
        )?;
        let mut request = [0; MAX_MESSAGE];
        let mut work = 0;
        for index in 0..self.control_images.len() {
            let image = self.control_images[index];
            let Some(length) = self
                .transport
                .poll_control(self.control, image, &mut request)?
            else {
                continue;
            };
            let bytes = request.get(..length).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid transport message length",
                )
            })?;
            if let Ok(message) = Message::decode(bytes)
                && message.header().schema_id == ARCHIVE_SCHEMA_ID
            {
                self.dispatch(image, &message)?;
            }
            work += 1;
        }
        Ok(work)
    }

    fn dispatch(&mut self, image: i64, message: &Message<'_>) -> Result<(), RecordingError> {
        let template = message.header().template_id;
        if template == AUTH_CONNECT {
            return self.connect(image, message);
        }
        let Some(session) = message.fixed(0) else {
            return Ok(());
        };
        if self
            .sessions
            .get(&session)
            .is_none_or(|entry| entry.image != image || entry.close)
        {
            return Ok(());
        }
        if template == CLOSE_SESSION {
            self.sessions
                .get_mut(&session)
                .expect("known session")
                .close = true;
            return Ok(());
        }
        let Some(correlation) = message.fixed(1) else {
            return Ok(());
        };
        let scalar = |index| message.fixed(index).unwrap_or(NULL);
        match template {
            ARCHIVE_ID => self.reply(session, correlation, self.storage.archive_id(), 0, ""),
            KEEP_ALIVE => {}
            START_RECORDING | START_RECORDING_2 => {
                let auto_stop = template == START_RECORDING_2 && scalar(4) == 1;
                self.start_subscription(
                    session,
                    correlation,
                    scalar(2) as i32,
                    scalar(3),
                    auto_stop,
                    channel(message),
                )?;
            }
            STOP_RECORDING => {
                let id = channel(message)
                    .and_then(|channel| channel_details(channel, scalar(2) as i32).ok())
                    .and_then(|(_, key)| {
                        self.subscriptions
                            .iter()
                            .find(|(_, entry)| entry.key == key)
                            .map(|(&id, _)| id)
                    });
                self.stop_command(session, correlation, id)?;
            }
            STOP_SUBSCRIPTION => self.stop_command(session, correlation, Some(scalar(2)))?,
            REPLAY | BOUNDED_REPLAY => {
                let bounded = template == BOUNDED_REPLAY;
                let shift = usize::from(bounded);
                self.start_replay(super::replay::Request {
                    session,
                    correlation,
                    id: RecordingId(scalar(2)),
                    position: scalar(3),
                    length: scalar(4),
                    channel: channel(message),
                    stream_id: scalar(5 + shift) as i32,
                    file_io_limit: scalar(6 + shift) as i32,
                    counter_id: bounded.then(|| scalar(5) as i32),
                })?;
            }
            STOP_REPLAY => {
                self.stop_replay(scalar(2))?;
                self.reply(session, correlation, NULL, 0, "");
            }
            STOP_ALL_REPLAYS => {
                self.stop_all_replays(RecordingId(scalar(2)))?;
                self.reply(session, correlation, NULL, 0, "");
            }
            START_POSITION | RECORDING_POSITION | STOP_POSITION | MAX_RECORDED_POSITION => {
                let id = RecordingId(scalar(2));
                if let Some(recording) = self.storage.recording(id)? {
                    let active = self.storage.recording_position(id);
                    let position = match template {
                        START_POSITION => Some(recording.stream.start_position),
                        RECORDING_POSITION => active,
                        STOP_POSITION => recording.stop_position,
                        _ => active.or(recording.stop_position),
                    };
                    self.reply(session, correlation, position.unwrap_or(NULL), 0, "");
                } else {
                    self.reply(
                        session,
                        correlation,
                        UNKNOWN_RECORDING,
                        1,
                        "unknown recording ID",
                    );
                }
            }
            _ => self.reply(
                session,
                correlation,
                0,
                1,
                "request not supported by the recording service",
            ),
        }
        Ok(())
    }

    fn connect(&mut self, image: i64, message: &Message<'_>) -> Result<(), RecordingError> {
        if self.sessions.len() >= self.config.max_control_sessions {
            return Ok(());
        }
        let Some(channel) = channel(message) else {
            return Ok(());
        };
        if !(channel.starts_with("aeron:ipc") || channel.starts_with("aeron:udp?"))
            || channel.contains("control-mode=response")
            || channel.contains('\0')
        {
            return Ok(());
        }
        let session = self.next_session;
        self.next_session = session
            .checked_add(1)
            .ok_or_else(|| io::Error::other("control session ID exhausted"))?;
        let stream_id = message.fixed(1).expect("auth connect stream") as i32;
        let publication = match self.transport.publication(channel, stream_id) {
            Ok(publication) => publication,
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        self.sessions.insert(
            session,
            Session {
                image,
                publication,
                queue: VecDeque::new(),
                blocked_since: None,
                close: false,
            },
        );
        let correlation = message.fixed(0).expect("auth connect correlation");
        let version = message.fixed(2).expect("auth connect version");
        if version >> 16 == PROTOCOL_VERSION >> 16 {
            self.reply(session, correlation, session, 0, "");
        } else {
            self.reply(
                session,
                correlation,
                0,
                1,
                "unsupported Archive protocol version",
            );
        }
        Ok(())
    }

    fn start_subscription(
        &mut self,
        session: i64,
        correlation: i64,
        stream_id: i32,
        source: i64,
        auto_stop: bool,
        channel: Option<&str>,
    ) -> Result<(), RecordingError> {
        if self.subscriptions.len() >= self.config.max_recordings
            || self.recordings.len() >= self.config.max_recordings
        {
            self.reply(
                session,
                correlation,
                MAX_RECORDINGS,
                1,
                "max concurrent recordings reached",
            );
            return Ok(());
        }
        let Some((original, stripped, key)) = channel.and_then(|original| {
            channel_details(original, stream_id)
                .ok()
                .map(|(stripped, key)| (original, stripped, key))
        }) else {
            self.reply(session, correlation, 0, 1, "invalid recording channel");
            return Ok(());
        };
        if self.subscriptions.values().any(|entry| entry.key == key) {
            self.reply(
                session,
                correlation,
                ACTIVE_SUBSCRIPTION,
                1,
                "recording subscription already active",
            );
            return Ok(());
        }
        let subscription_channel = match source {
            0 if stripped.starts_with("aeron:udp") => format!("aeron-spy:{stripped}"),
            0 | 1 => stripped.clone(),
            _ => {
                self.reply(session, correlation, 0, 1, "invalid recording source");
                return Ok(());
            }
        };
        match self.transport.subscribe(&subscription_channel, stream_id) {
            Ok(id) => {
                self.subscriptions.insert(
                    id,
                    Subscription {
                        session,
                        correlation,
                        stream_id,
                        original: original.into(),
                        stripped,
                        key,
                        auto_stop,
                        announced: false,
                    },
                );
            }
            Err(error) => self.reply(session, correlation, 0, 1, &error.to_string()),
        }
        Ok(())
    }

    fn stop_command(
        &mut self,
        session: i64,
        correlation: i64,
        id: Option<i64>,
    ) -> Result<(), RecordingError> {
        let Some(id) = id.filter(|id| self.subscriptions.contains_key(id)) else {
            self.reply(
                session,
                correlation,
                UNKNOWN_SUBSCRIPTION,
                1,
                "no recording subscription found",
            );
            return Ok(());
        };
        let completions = self.stop_subscription(id)?;
        self.reply(session, correlation, NULL, 0, "");
        for completion in completions {
            self.signal(&completion, 1);
        }
        self.subscriptions.remove(&id);
        Ok(())
    }

    pub(super) fn reply(
        &mut self,
        session: i64,
        correlation: i64,
        relevant: i64,
        code: i64,
        error: &str,
    ) {
        let bytes = error.as_bytes();
        self.enqueue(
            session,
            CONTROL_RESPONSE,
            &[session, correlation, relevant, code, PROTOCOL_VERSION],
            &[&bytes[..bytes.len().min(256)]],
        );
    }

    pub(super) fn signal(&mut self, completion: &Completion, signal: i64) {
        let subscription = &self.subscriptions[&completion.subscription];
        let session = subscription.session;
        let correlation = subscription.correlation;
        self.enqueue(
            session,
            RECORDING_SIGNAL,
            &[
                session,
                correlation,
                completion.recording.0,
                completion.subscription,
                completion.position,
                signal,
            ],
            &[],
        );
    }

    fn enqueue(&mut self, session: i64, id: u16, fixed: &[i64], variable: &[&[u8]]) {
        if let Some(entry) = self.sessions.get_mut(&session) {
            if entry.queue.len() == MAX_PENDING {
                entry.close = true;
                return;
            }
            let mut buffer = [0; 512];
            let length = encode(
                &mut buffer,
                template(ARCHIVE_SCHEMA_ID, id).expect("control layout"),
                fixed,
                variable,
            )
            .unwrap_or_else(|error: CodecError| {
                panic!("invalid internal control response: {error}")
            });
            entry.queue.push_back(buffer[..length].to_vec());
        }
    }

    pub(super) fn flush_responses(&mut self) -> Result<usize, RecordingError> {
        let mut work = 0;
        let now = Instant::now();
        self.closed_sessions.clear();
        for (&id, session) in &mut self.sessions {
            if session.close || !self.control_images.contains(&session.image) {
                self.closed_sessions.push(id);
                continue;
            }
            if let Some(message) = session.queue.front() {
                let outcome = match self.transport.offer(session.publication, message) {
                    Ok(outcome) => outcome,
                    Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
                        OfferOutcome::Closed
                    }
                    Err(error) => return Err(error.into()),
                };
                match outcome {
                    OfferOutcome::Published => {
                        session.queue.pop_front();
                        session.blocked_since = None;
                        work += 1;
                    }
                    OfferOutcome::BackPressured
                    | OfferOutcome::AdminAction
                    | OfferOutcome::NotConnected => {
                        let since = session.blocked_since.get_or_insert(now);
                        if now.duration_since(*since) >= self.config.response_timeout {
                            self.closed_sessions.push(id);
                        }
                    }
                    OfferOutcome::Closed | OfferOutcome::MaxPositionExceeded => {
                        self.closed_sessions.push(id)
                    }
                }
            }
        }
        for id in self.closed_sessions.drain(..) {
            let session = self.sessions.remove(&id).expect("live session");
            self.transport.remove_publication(session.publication)?;
            work += 1;
        }
        Ok(work)
    }
}

fn channel<'a>(message: &Message<'a>) -> Option<&'a str> {
    let bytes = message.variable().next()??;
    if !bytes.is_ascii() || bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

fn channel_details(channel: &str, stream_id: i32) -> Result<(String, String), ()> {
    let (media, query) = channel.split_once('?').unwrap_or((channel, ""));
    if !matches!(media, "aeron:ipc" | "aeron:udp") {
        return Err(());
    }
    let mut parameters = BTreeMap::new();
    for part in query.split('|').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=').ok_or(())?;
        if key.is_empty() || value.is_empty() || parameters.insert(key, value).is_some() {
            return Err(());
        }
    }
    let mut key = format!("{stream_id}:{media}");
    for name in ["endpoint", "interface", "control", "session-id", "tags"] {
        if let Some(value) = parameters.get(name) {
            key.push('|');
            key.push_str(name);
            key.push('=');
            key.push_str(value);
        }
    }
    for name in [
        "term-length",
        "mtu",
        "init-term-id",
        "term-id",
        "term-offset",
        "sparse",
        "linger",
        "eos",
    ] {
        parameters.remove(name);
    }
    let mut stripped = media.to_owned();
    let mut delimiter = '?';
    for (name, value) in parameters {
        stripped.push(delimiter);
        stripped.push_str(name);
        stripped.push('=');
        stripped.push_str(value);
        delimiter = '|';
    }
    Ok((stripped, key))
}
