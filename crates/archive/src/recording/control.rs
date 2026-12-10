use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};
use std::time::{Duration, Instant};

use aerolith_codec::{ARCHIVE_SCHEMA_ID, Message, encode, template};

use crate::storage::{RecordingId, StorageError};
use crate::transport::OfferOutcome;

use super::{
    Completion, MAX_MESSAGE, MAX_PENDING, NULL, RecordingArchive, RecordingError,
    RecordingTransport, Session, Subscription,
};

use super::listing::{
    FIND_LAST_MATCHING, LIST_RECORDING, LIST_RECORDINGS, LIST_RECORDINGS_FOR_URI,
    LIST_SUBSCRIPTIONS,
};

use super::Authentication;
use super::management::{
    ATTACH, DELETE_DETACHED, DETACH, MIGRATE, PURGE_RECORDING, PURGE_SEGMENTS, TRUNCATE,
};
use super::replication::{REPLICATE, REPLICATE_2, STOP_REPLICATION, TAGGED_REPLICATE};
use super::security::SessionAuth;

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
const CHALLENGE: u16 = 59;
const CHALLENGE_RESPONSE: u16 = 60;
const KEEP_ALIVE: u16 = 61;
const REPLAY_TOKEN: u16 = 105;
const PING: u16 = 106;
const UPDATE_CHANNEL: u16 = 107;
const LIVENESS_INTERVAL: Duration = Duration::from_secs(1);
const START_RECORDING_2: u16 = 63;
const EXTEND_RECORDING: u16 = 11;
const EXTEND_RECORDING_2: u16 = 64;
const STOP_RECORDING_BY_ID: u16 = 65;
const MAX_RECORDED_POSITION: u16 = 67;
const ARCHIVE_ID: u16 = 68;

const PROTOCOL_VERSION: i64 = (1 << 16) | (12 << 8);
const UNKNOWN_RECORDING: i64 = 5;
const ACTIVE_SUBSCRIPTION: i64 = 3;
const UNKNOWN_SUBSCRIPTION: i64 = 4;
const MAX_RECORDINGS: i64 = 8;

struct SubscriptionRequest<'a> {
    session: i64,
    correlation: i64,
    stream_id: i32,
    source: i64,
    auto_stop: bool,
    channel: Option<&'a str>,
    extension: Option<RecordingId>,
}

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
        let Some(entry) = self.sessions.get(&session).filter(|entry| !entry.close) else {
            return Ok(());
        };
        let replay_channel = matches!(template, REPLAY | BOUNDED_REPLAY)
            .then(|| channel(message))
            .flatten();
        let mut bound_channel = None;
        if replay_channel.is_some_and(response_mode) {
            let token_index = if template == BOUNDED_REPLAY { 8 } else { 7 };
            let token = message.fixed(token_index).unwrap_or(NULL);
            let requested_recording = message.fixed(2).map(RecordingId);
            if entry
                .replay_tokens
                .get(&token)
                .is_none_or(|(recording, issued)| {
                    Some(*recording) != requested_recording
                        || issued.elapsed() >= self.config.response_timeout
                })
            {
                // There may be no authenticated channel on which to send this error.
                if entry.image == image
                    && let Some(correlation) = message.fixed(1)
                {
                    self.reply(
                        session,
                        correlation,
                        0,
                        1,
                        "invalid or expired replay token",
                    );
                }
                return Ok(());
            }
            bound_channel = replay_channel.map(|uri| bind_response_channel(uri, image));
        } else if entry.image != image {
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
        if template == CHALLENGE_RESPONSE {
            if let SessionAuth::Challenged(state) = &self.sessions[&session].auth
                && let Some(credentials) = message.variable().next().flatten()
            {
                let decision = self.security.respond(state, credentials);
                self.apply_authentication(session, correlation, decision)?;
            }
            return Ok(());
        }
        let SessionAuth::Authenticated(principal) = &self.sessions[&session].auth else {
            return Ok(());
        };
        if !self
            .security
            .authorize(principal, ARCHIVE_SCHEMA_ID, template)
        {
            self.reply(session, correlation, 13, 1, "unauthorised action");
            return Ok(());
        }
        let scalar = |index| message.fixed(index).unwrap_or(NULL);
        match template {
            ARCHIVE_ID => self.reply(session, correlation, self.storage.archive_id(), 0, ""),
            KEEP_ALIVE => {}
            REPLAY_TOKEN => self.issue_replay_token(session, correlation, RecordingId(scalar(2))),
            LIST_RECORDING
            | LIST_RECORDINGS
            | LIST_RECORDINGS_FOR_URI
            | LIST_SUBSCRIPTIONS
            | FIND_LAST_MATCHING => {
                self.start_listing(session, correlation, message);
            }
            START_RECORDING | START_RECORDING_2 | EXTEND_RECORDING | EXTEND_RECORDING_2 => {
                let extends = matches!(template, EXTEND_RECORDING | EXTEND_RECORDING_2);
                let shift = usize::from(extends);
                self.start_subscription(SubscriptionRequest {
                    session,
                    correlation,
                    stream_id: scalar(2 + shift) as i32,
                    source: scalar(3 + shift),
                    auto_stop: matches!(template, START_RECORDING_2 | EXTEND_RECORDING_2)
                        && scalar(4 + shift) == 1,
                    channel: channel(message),
                    extension: extends.then(|| RecordingId(scalar(2))),
                })?;
            }
            STOP_RECORDING => {
                let id = channel(message)
                    .and_then(|channel| channel_details(channel, scalar(2) as i32).ok())
                    .and_then(|(_, key)| {
                        self.subscriptions
                            .iter()
                            .find(|(_, entry)| !entry.retiring && entry.key == key)
                            .map(|(&id, _)| id)
                    });
                self.stop_command(session, correlation, id)?;
            }
            STOP_SUBSCRIPTION => self.stop_command(session, correlation, Some(scalar(2)))?,
            STOP_RECORDING_BY_ID => {
                self.stop_by_recording(session, correlation, RecordingId(scalar(2)))?
            }
            REPLAY | BOUNDED_REPLAY => {
                let bounded = template == BOUNDED_REPLAY;
                let shift = usize::from(bounded);
                self.start_replay(super::replay::Request {
                    session,
                    correlation,
                    id: RecordingId(scalar(2)),
                    position: scalar(3),
                    length: scalar(4),
                    channel: bound_channel.as_deref().or(replay_channel),
                    stream_id: scalar(5 + shift) as i32,
                    file_io_limit: scalar(6 + shift) as i32,
                    counter_id: bounded.then(|| scalar(5) as i32),
                })?;
            }
            REPLICATE | REPLICATE_2 | TAGGED_REPLICATE => {
                self.start_replication(session, correlation, message)?
            }
            STOP_REPLICATION => self.stop_replication(session, correlation, scalar(2))?,
            STOP_REPLAY => {
                self.stop_replay(scalar(2))?;
                self.reply(session, correlation, NULL, 0, "");
            }
            STOP_ALL_REPLAYS => {
                self.stop_all_replays(RecordingId(scalar(2)))?;
                self.reply(session, correlation, NULL, 0, "");
            }
            TRUNCATE | DETACH | DELETE_DETACHED | PURGE_SEGMENTS | ATTACH | MIGRATE
            | PURGE_RECORDING => {
                self.edit_history(
                    session,
                    correlation,
                    template,
                    RecordingId(scalar(2)),
                    scalar(3),
                )?;
            }
            UPDATE_CHANNEL => {
                if self.sessions[&session].listing.is_some() {
                    self.reply(
                        session,
                        correlation,
                        1,
                        1,
                        "active listing already in progress",
                    );
                } else if let Some((original, stripped)) = channel(message).and_then(|channel| {
                    channel_details(channel, 0)
                        .ok()
                        .map(|(stripped, _)| (channel, stripped))
                }) {
                    let id = RecordingId(scalar(2));
                    match self
                        .storage
                        .update_recording_channel(id, &stripped, original)
                    {
                        Ok(()) => self.reply(session, correlation, NULL, 0, ""),
                        Err(StorageError::UnknownRecording(_)) => {
                            self.reply(session, correlation, id.0, 2, "")
                        }
                        Err(error) => self.reply(session, correlation, 0, 1, &error.to_string()),
                    }
                } else {
                    self.reply(session, correlation, 0, 1, "invalid recording channel");
                }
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
        if !matches!(channel.split('?').next(), Some("aeron:ipc" | "aeron:udp")) {
            return Ok(());
        }
        let response_channel =
            response_mode(channel).then(|| bind_response_channel(channel, image));
        let channel = response_channel.as_deref().unwrap_or(channel);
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
                listing: None,
                auth: SessionAuth::Pending,
                activity: Instant::now(),
                replay_tokens: BTreeMap::new(),
                blocked_since: None,
                close: false,
            },
        );
        let correlation = message.fixed(0).expect("auth connect correlation");
        let version = message.fixed(2).expect("auth connect version");
        if version >> 16 == PROTOCOL_VERSION >> 16 {
            let credentials = message.variable().nth(1).flatten().unwrap_or_default();
            let decision = self.security.authenticate(credentials);
            self.apply_authentication(session, correlation, decision)?;
        } else {
            self.sessions.get_mut(&session).expect("new session").auth = SessionAuth::Rejected;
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

    fn apply_authentication(
        &mut self,
        session: i64,
        correlation: i64,
        decision: Authentication,
    ) -> Result<(), RecordingError> {
        let entry = self.sessions.get_mut(&session).expect("live session");
        match decision {
            Authentication::Accept { principal } if principal.len() <= MAX_MESSAGE => {
                entry.auth = SessionAuth::Authenticated(principal);
                self.reply(session, correlation, session, 0, "");
            }
            Authentication::Challenge { payload, state }
                if payload.len() <= MAX_MESSAGE - 32 && state.len() <= MAX_MESSAGE =>
            {
                entry.auth = SessionAuth::Challenged(state);
                self.enqueue(
                    session,
                    encode_control(
                        CHALLENGE,
                        &[session, correlation, PROTOCOL_VERSION],
                        &[&payload],
                    )?,
                );
            }
            _ => {
                entry.auth = SessionAuth::Rejected;
                self.reply(session, correlation, 10, 1, "authentication rejected");
            }
        }
        Ok(())
    }

    fn issue_replay_token(&mut self, session: i64, correlation: i64, recording: RecordingId) {
        let entry = self.sessions.get_mut(&session).expect("live session");
        entry
            .replay_tokens
            .retain(|_, (_, time)| time.elapsed() < self.config.response_timeout);
        if entry.replay_tokens.len() >= MAX_PENDING {
            self.reply(
                session,
                correlation,
                0,
                1,
                "too many outstanding replay tokens",
            );
            return;
        }
        let mut bytes = [0; 8];
        if let Err(error) =
            std::fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(&mut bytes))
        {
            self.reply(session, correlation, 0, 1, &error.to_string());
            return;
        }
        let token = i64::from_ne_bytes(bytes);
        if token == NULL || entry.replay_tokens.contains_key(&token) {
            self.reply(session, correlation, 0, 1, "replay token collision");
            return;
        }
        entry
            .replay_tokens
            .insert(token, (recording, Instant::now()));
        self.reply(session, correlation, token, 0, "");
    }

    fn start_subscription(
        &mut self,
        request: SubscriptionRequest<'_>,
    ) -> Result<(), RecordingError> {
        let SubscriptionRequest {
            session,
            correlation,
            stream_id,
            source,
            auto_stop,
            channel,
            extension,
        } = request;
        if let Some(id) = extension {
            let record = self.storage.recording(id)?;
            if record
                .as_ref()
                .is_none_or(|descriptor| descriptor.stream.stream_id != stream_id)
            {
                self.reply(
                    session,
                    correlation,
                    UNKNOWN_RECORDING,
                    1,
                    "unknown recording or mismatched stream",
                );
                return Ok(());
            }
            if self.storage.recording_position(id).is_some()
                || self.replications.iter().any(|entry| entry.targets(id))
                || self
                    .subscriptions
                    .values()
                    .any(|entry| entry.extension == Some(id) && !entry.retiring)
            {
                self.reply(
                    session,
                    correlation,
                    2,
                    1,
                    "recording is active or has an extension subscription",
                );
                return Ok(());
            }
        }
        if self.subscriptions.len() >= self.config.max_recordings
            || self.storage.active_recording_count() >= self.config.max_recordings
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
        if self
            .subscriptions
            .values()
            .any(|entry| !entry.retiring && entry.key == key)
        {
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
                        extension,
                        announced: false,
                        retiring: false,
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
        let Some(id) = id.filter(|id| {
            self.subscriptions
                .get(id)
                .is_some_and(|entry| !entry.retiring)
        }) else {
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

    fn stop_by_recording(
        &mut self,
        session: i64,
        correlation: i64,
        id: RecordingId,
    ) -> Result<(), RecordingError> {
        let key = self
            .recordings
            .iter()
            .find_map(|(&key, recording)| (recording.id == id).then_some(key));
        if let Some(key) = key {
            let subscription = self
                .subscriptions
                .get_mut(&key.0)
                .expect("recording subscription");
            let found = !subscription.retiring;
            subscription.retiring = true;
            let completion = self.finish(key)?.expect("active recording");
            self.reply(session, correlation, i64::from(found), 0, "");
            self.signal(&completion, 1);
            self.close_retired_subscription(key.0)?;
        } else if self.storage.recording(id)?.is_some() {
            self.reply(session, correlation, 0, 0, "");
        } else {
            self.reply(
                session,
                correlation,
                UNKNOWN_RECORDING,
                1,
                "unknown recording ID",
            );
        }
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
        self.enqueue(
            session,
            response_message(session, correlation, relevant, code, error)
                .expect("bounded control response"),
        );
    }

    pub(super) fn signal(&mut self, completion: &Completion, signal: i64) {
        let subscription = &self.subscriptions[&completion.subscription];
        let session = subscription.session;
        let correlation = subscription.correlation;
        self.send_recording_signal(
            session,
            correlation,
            completion.recording.0,
            completion.subscription,
            completion.position,
            signal,
        );
    }

    pub(super) fn send_recording_signal(
        &mut self,
        session: i64,
        correlation: i64,
        recording: i64,
        subscription: i64,
        position: i64,
        signal: i64,
    ) {
        self.enqueue(
            session,
            encode_control(
                RECORDING_SIGNAL,
                &[
                    session,
                    correlation,
                    recording,
                    subscription,
                    position,
                    signal,
                ],
                &[],
            )
            .expect("fixed recording signal"),
        );
    }

    pub(super) fn delete_signal(&mut self, session: i64, correlation: i64, id: RecordingId) {
        self.send_recording_signal(session, correlation, id.0, NULL, NULL, 6);
    }

    fn enqueue(&mut self, session: i64, message: Vec<u8>) {
        if let Some(entry) = self.sessions.get_mut(&session) {
            if entry.queue.len() == MAX_PENDING {
                entry.close = true;
                return;
            }
            entry.queue.push_back(message);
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
            let unauthenticated = matches!(
                session.auth,
                SessionAuth::Pending | SessionAuth::Challenged(_)
            );
            if unauthenticated
                && now.duration_since(session.activity) >= self.config.response_timeout
            {
                self.closed_sessions.push(id);
                continue;
            }
            if session.queue.is_empty()
                && matches!(session.auth, SessionAuth::Authenticated(_))
                && now.duration_since(session.activity) >= LIVENESS_INTERVAL
            {
                session.queue.push_back(encode_control(PING, &[id], &[])?);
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
                        if session.queue.is_empty()
                            && session
                                .listing
                                .as_ref()
                                .is_some_and(super::listing::Listing::finished)
                        {
                            session.listing = None;
                        }
                        session.blocked_since = None;
                        if matches!(session.auth, SessionAuth::Authenticated(_)) {
                            session.activity = now;
                        }
                        if matches!(session.auth, SessionAuth::Rejected) {
                            self.closed_sessions.push(id);
                        }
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

pub(super) fn response_message(
    session: i64,
    correlation: i64,
    relevant: i64,
    code: i64,
    error: &str,
) -> Result<Vec<u8>, RecordingError> {
    let bytes = error.as_bytes();
    encode_control(
        CONTROL_RESPONSE,
        &[session, correlation, relevant, code, PROTOCOL_VERSION],
        &[&bytes[..bytes.len().min(256)]],
    )
}

pub(super) fn encode_control(
    id: u16,
    fixed: &[i64],
    variable: &[&[u8]],
) -> Result<Vec<u8>, RecordingError> {
    let layout = template(ARCHIVE_SCHEMA_ID, id).expect("known response template");
    let size = 8
        + usize::from(layout.block_length)
        + variable.iter().map(|field| 4 + field.len()).sum::<usize>();
    if size > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "control response exceeds message capacity",
        )
        .into());
    }
    let mut buffer = vec![0; size];
    encode(&mut buffer, layout, fixed, variable).map_err(io::Error::other)?;
    Ok(buffer)
}

pub(super) fn channel<'a>(message: &Message<'a>) -> Option<&'a str> {
    let bytes = message.variable().next()??;
    if !bytes.is_ascii() || bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

pub(crate) fn response_mode(channel: &str) -> bool {
    channel
        .split_once('?')
        .is_some_and(|(_, query)| query.split('|').any(|part| part == "control-mode=response"))
}

pub(crate) fn bind_response_channel(channel: &str, correlation: i64) -> String {
    let (media, mut query) = channel.split_once('?').unwrap_or((channel, ""));
    query = query.trim_end_matches('|');
    let mut bound = format!("{media}?response-correlation-id={correlation}");
    for part in query
        .split('|')
        .filter(|part| !part.is_empty() && !part.starts_with("response-correlation-id="))
    {
        bound.push('|');
        bound.push_str(part);
    }
    bound
}

pub(super) fn channel_details(channel: &str, stream_id: i32) -> Result<(String, String), ()> {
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
