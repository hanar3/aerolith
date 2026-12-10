//! Caller-driven replay delivery, live merge, and resume from a committed position.

use std::io;
use std::time::{Duration, Instant};

use aerolith_codec::frame::{FrameHeader, FrameKind};

use crate::recording::{BlockPoll, RecordingTransport};
use crate::storage::RecordingId;

use super::{
    ArchiveClient, ClientError, ClientTransport, Credentials, Event, PositionKind, Request,
};

#[derive(Clone)]
pub struct ReplayMergeConfig {
    pub recording: RecordingId,
    pub position: i64,
    pub stream: i32,
    /// The live publication's Aeron session ID.
    pub session: i32,
    pub destinations: MergeDestinations,
    pub timeout: Duration,
}

/// The replay endpoint can use an ephemeral port. An ephemeral live endpoint
/// also requires a dynamic MDC control address.
#[derive(Clone)]
pub struct MergeDestinations {
    pub replay_destination: String,
    pub live_destination: String,
}

#[derive(Clone)]
pub struct PersistentConfig {
    pub recording: RecordingId,
    pub position: i64,
    pub stream: i32,
    pub replay_channel: String,
    pub merge: Option<MergeDestinations>,
    pub timeout: Duration,
    pub retry_delay: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubscriptionPoll {
    Pending,
    Delivered,
    Merged,
    Exhausted,
    Reconnecting,
}

#[derive(Clone, Copy)]
enum State {
    Connect,
    Descriptor,
    Prepare,
    Token,
    Replay,
    Image,
    Deliver,
    Position,
    StopReplay,
    VerifyStop,
    End,
}

/// Owns the control session and one data subscription. Callback acceptance
/// commits a complete aligned block. Returning false leaves its position intact.
pub struct ReplayMerge<T: ClientTransport + RecordingTransport, C: Credentials = ()> {
    client: ArchiveClient<T, C>,
    recording: RecordingId,
    position: i64,
    stream: i32,
    channel: String,
    destinations: Option<MergeDestinations>,
    expected_session: Option<i32>,
    merge_session: Option<i32>,
    persistent: bool,
    images: Vec<i64>,
    replay_destination_added: bool,
    next_position_check: Instant,
    stop: Option<i64>,
    timeout: Duration,
    state: State,
    subscription: Option<i64>,
    image: Option<i64>,
    replay: Option<i64>,
    started: Instant,
    live: bool,
    merged: bool,
}

impl<T: ClientTransport + RecordingTransport, C: Credentials> ReplayMerge<T, C> {
    pub fn new(
        client: ArchiveClient<T, C>,
        config: ReplayMergeConfig,
    ) -> Result<Self, ClientError> {
        if config.position < 0 || config.position % 32 != 0 || config.timeout.is_zero() {
            return Err(ClientError::Protocol(
                "invalid replay merge position or timeout",
            ));
        }
        validate_destinations(&config.destinations)?;
        let settings = PersistentConfig {
            position: config.position,
            recording: config.recording,
            stream: config.stream,
            replay_channel: config.destinations.replay_destination.clone(),
            timeout: config.timeout,
            retry_delay: Duration::ZERO,
            merge: Some(config.destinations),
        };
        let mut delivery = Self::delivery(client, &settings, settings.position, false);
        delivery.expected_session = Some(config.session);
        Ok(delivery)
    }

    fn delivery(
        client: ArchiveClient<T, C>,
        config: &PersistentConfig,
        position: i64,
        persistent: bool,
    ) -> Self {
        Self {
            client,
            recording: config.recording,
            position,
            stream: config.stream,
            channel: config.replay_channel.clone(),
            destinations: config.merge.clone(),
            expected_session: None,
            merge_session: None,
            persistent,
            images: Vec::with_capacity(1),
            replay_destination_added: false,
            next_position_check: Instant::now(),
            stop: None,
            timeout: config.timeout,
            state: State::Connect,
            subscription: None,
            image: None,
            replay: None,
            started: Instant::now(),
            live: false,
            merged: false,
        }
    }

    pub fn position(&self) -> i64 {
        self.position
    }
    pub fn is_merged(&self) -> bool {
        self.merged
    }

    pub fn poll(
        &mut self,
        mut consume: impl FnMut(i64, &[u8]) -> bool,
    ) -> Result<SubscriptionPoll, ClientError> {
        let event = self.client.poll()?;
        if let Some(Event::Rejected(error)) = event {
            return Err(ClientError::Rejected(error));
        }
        if matches!(self.state, State::End) {
            return Ok(SubscriptionPoll::Exhausted);
        }
        if self.started.elapsed() >= self.timeout
            && (self.image.is_none()
                || (!self.persistent && self.merge_session.is_some() && !self.merged))
        {
            return Err(ClientError::Timeout);
        }
        match (self.state, event) {
            (State::Connect, _) if self.client.connected => {
                self.client
                    .begin(Request::ListRecording { id: self.recording })?;
                self.state = State::Descriptor;
                self.started = Instant::now();
            }
            (State::Descriptor, Some(Event::ListingEnd { .. })) => {
                return Err(ClientError::Protocol(
                    "subscription recording does not exist",
                ));
            }
            (State::Descriptor, Some(Event::Recording { descriptor, .. })) => {
                if self.position == PersistentConfig::FROM_START {
                    self.position = descriptor.stream.start_position;
                }
                if self.position < descriptor.stream.start_position
                    || descriptor
                        .stop_position
                        .is_some_and(|stop| self.position > stop)
                {
                    return Err(ClientError::Protocol(
                        "subscription position outside recording",
                    ));
                }
                self.stop = descriptor.stop_position;
                if self.stop == Some(self.position) {
                    self.state = State::End;
                    return Ok(SubscriptionPoll::Exhausted);
                }
                if descriptor.stop_position.is_none()
                    && let Some(destinations) = &self.destinations
                {
                    self.channel.clone_from(&destinations.replay_destination);
                    if descriptor.stream.stream_id != self.stream {
                        return Err(ClientError::Protocol(
                            "live stream differs from the recording",
                        ));
                    }
                    let session = descriptor.stream.session_id;
                    if self
                        .expected_session
                        .is_some_and(|expected| expected != session)
                    {
                        return Err(ClientError::Protocol(
                            "live session differs from the recording",
                        ));
                    }
                    self.merge_session = Some(session);
                    let channel = format!("aeron:udp?control-mode=manual|session-id={session}");
                    self.subscription = Some(RecordingTransport::subscribe(
                        &mut self.client.transport,
                        &channel,
                        self.stream,
                    )?);
                    self.state = State::Prepare;
                } else {
                    self.prepare_plain_replay()?;
                }
            }
            (State::Prepare, _) => self.prepare_replay()?,
            (State::Token, Some(Event::Response { relevant_id, .. })) => {
                self.client.begin_response_replay(super::ResponseReplay {
                    id: self.recording,
                    position: self.position,
                    length: self.replay_length(),
                    stream: self.stream,
                    channel: &self.channel,
                    subscription: self.subscription.expect("response subscription"),
                    token: relevant_id,
                    file_io_limit: None,
                })?;
                self.state = State::Replay;
            }
            (State::Replay, Some(Event::Response { relevant_id, .. })) => {
                self.replay = Some(relevant_id);
                if self.subscription.is_none() {
                    let channel = parameter(
                        &self.channel,
                        "session-id",
                        &(relevant_id as i32).to_string(),
                    );
                    self.subscription = Some(RecordingTransport::subscribe(
                        &mut self.client.transport,
                        &channel,
                        self.stream,
                    )?);
                }
                self.state = State::Image;
                self.started = Instant::now();
            }
            (State::Image, _) => {
                let subscription = self.subscription.expect("replay subscription");
                self.images.clear();
                self.client
                    .transport
                    .images(subscription, 1, &mut self.images)?;
                if let Some(&image) = self.images.first()
                    && let Some(info) = self.client.transport.image_info(subscription, image)?
                {
                    if info.join_position != self.position
                        || self.replay.map(|id| id as i32) != Some(info.session_id)
                    {
                        return Err(ClientError::Protocol(
                            "replay image position or identity changed",
                        ));
                    }
                    self.image = Some(image);
                    self.state = State::Deliver;
                    self.started = Instant::now();
                }
            }
            (State::Position, Some(Event::Response { relevant_id, .. })) => {
                self.try_join(relevant_id)?;
            }
            (State::StopReplay, Some(Event::Response { .. })) => {
                self.merged = true;
                self.replay = None;
                self.state = State::Deliver;
                return Ok(SubscriptionPoll::Merged);
            }
            (State::VerifyStop, Some(Event::Response { relevant_id, .. })) => {
                if relevant_id != self.position {
                    return Err(ClientError::Disconnected);
                }
                self.replay = None;
                self.state = State::End;
                return Ok(SubscriptionPoll::Exhausted);
            }
            _ => {}
        }
        if matches!(
            self.state,
            State::Deliver | State::Position | State::StopReplay
        ) {
            let image = self.image.expect("replay image");
            let subscription = self.subscription.expect("replay subscription");
            let mut malformed = false;
            let result =
                self.client
                    .transport
                    .poll_block(subscription, image, 1024 * 1024, |block| {
                        let Ok(next) = end_position(self.position, block) else {
                            malformed = true;
                            return false;
                        };
                        if !consume(self.position, block) {
                            return false;
                        }
                        self.position = next;
                        true
                    })?;
            if malformed {
                return Err(ClientError::Protocol("invalid replay block"));
            }
            if self.stop == Some(self.position) {
                self.replay = None;
                self.state = State::End;
                if result != BlockPoll::Consumed {
                    return Ok(SubscriptionPoll::Exhausted);
                }
            } else if result == BlockPoll::EndOfImage {
                if self.merge_session.is_some() {
                    return Err(ClientError::Disconnected);
                }
                self.client.begin(Request::RecordingPosition {
                    id: self.recording,
                    kind: PositionKind::Stop,
                })?;
                self.state = State::VerifyStop;
            } else if matches!(self.state, State::Deliver)
                && self.merge_session.is_some()
                && !self.merged
                && Instant::now() >= self.next_position_check
            {
                self.client.begin(Request::RecordingPosition {
                    id: self.recording,
                    kind: PositionKind::Maximum,
                })?;
                self.state = State::Position;
            }
            if result == BlockPoll::Consumed {
                self.started = Instant::now();
                return Ok(SubscriptionPoll::Delivered);
            }
        }
        Ok(SubscriptionPoll::Pending)
    }

    fn replay_length(&self) -> i64 {
        self.stop.map_or(-1, |stop| stop - self.position)
    }

    fn refresh_descriptor(&mut self, replay_channel: &str) -> Result<(), ClientError> {
        if let Some(subscription) = self.subscription.take() {
            self.client.transport.remove_subscription(subscription)?;
        }
        self.client
            .begin(Request::ListRecording { id: self.recording })?;
        self.channel.clear();
        self.channel.push_str(replay_channel);
        self.image = None;
        self.merge_session = None;
        self.replay_destination_added = false;
        self.live = false;
        self.merged = false;
        self.started = Instant::now();
        self.state = State::Descriptor;
        Ok(())
    }

    fn prepare_plain_replay(&mut self) -> Result<(), ClientError> {
        if crate::recording::control::response_mode(&self.channel) {
            self.subscription = Some(RecordingTransport::subscribe(
                &mut self.client.transport,
                &self.channel,
                self.stream,
            )?);
            self.client
                .begin(Request::ReplayToken { id: self.recording })?;
            self.state = State::Token;
        } else if wildcard_endpoint(&self.channel) {
            self.subscription = Some(RecordingTransport::subscribe(
                &mut self.client.transport,
                &self.channel,
                self.stream,
            )?);
            self.state = State::Prepare;
        } else {
            self.start_replay(self.channel.clone())?;
        }
        Ok(())
    }

    fn prepare_replay(&mut self) -> Result<(), ClientError> {
        let subscription = self.subscription.expect("registered replay subscription");
        if self.merge_session.is_some() && !self.replay_destination_added {
            match self
                .client
                .transport
                .add_destination(subscription, &self.channel)
            {
                Ok(()) => self.replay_destination_added = true,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }
        let channel = if wildcard_endpoint(&self.channel) {
            let Some(endpoint) = self.client.transport.subscription_endpoint(subscription)? else {
                return Ok(());
            };
            parameter(&self.channel, "endpoint", &endpoint)
        } else {
            self.channel.clone()
        };
        self.start_replay(channel)
    }

    fn start_replay(&mut self, mut channel: String) -> Result<(), ClientError> {
        if let Some(session) = self.merge_session {
            channel = merge_replay_channel(&channel, session);
        }
        self.client.begin(Request::Replay {
            id: self.recording,
            position: self.position,
            length: self.replay_length(),
            channel: &channel,
            stream: self.stream,
            counter: None,
        })?;
        self.state = State::Replay;
        Ok(())
    }

    fn try_join(&mut self, target: i64) -> Result<(), ClientError> {
        let merge = self.destinations.as_ref().expect("merge destinations");
        let subscription = self.subscription.expect("manual subscription");
        let image = self.image.expect("merge image");
        let Some(progress) = self.client.transport.image_progress(subscription, image)? else {
            return Err(ClientError::Disconnected);
        };
        let lag = target.saturating_sub(progress.position);
        self.next_position_check = Instant::now() + Duration::from_millis(10);
        self.state = State::Deliver;
        if !self.live {
            let info = self
                .client
                .transport
                .image_info(subscription, image)?
                .ok_or(ClientError::Disconnected)?;
            if target >= 0 && lag <= i64::from(info.term_length / 4).min(32 * 1024 * 1024) {
                self.client
                    .transport
                    .add_destination(subscription, &merge.live_destination)?;
                self.live = true;
                self.started = Instant::now();
            }
        } else if target >= 0 && lag <= 0 && progress.active_transports >= 2 {
            self.client
                .transport
                .remove_destination(subscription, &self.channel)?;
            self.client.begin(Request::StopReplay {
                replay: self.replay.expect("active replay"),
            })?;
            self.state = State::StopReplay;
        }
        Ok(())
    }
}

impl<T: ClientTransport + RecordingTransport, C: Credentials> Drop for ReplayMerge<T, C> {
    fn drop(&mut self) {
        if let Some(subscription) = self.subscription.take() {
            let _ = self.client.transport.remove_subscription(subscription);
        }
        if let Some(replay) = self.replay.take()
            && self.client.begin(Request::StopReplay { replay }).is_ok()
        {
            let _ = self.client.poll();
        }
        if self.client.begin_close().is_ok() {
            let _ = self.client.poll();
        }
    }
}

impl PersistentConfig {
    /// Resolve the initial cursor from the recording descriptor.
    pub const FROM_START: i64 = -1;
}

/// Reconnects with fresh transport ownership and resumes at the last block
/// accepted by the application. The caller supplies the initial durable cursor.
pub struct PersistentSubscription<T: ClientTransport + RecordingTransport, C: Credentials, F> {
    connect: F,
    config: PersistentConfig,
    delivery: Option<ReplayMerge<T, C>>,
    position: i64,
    retry_after: Instant,
}

impl<T, C, F> PersistentSubscription<T, C, F>
where
    T: ClientTransport + RecordingTransport,
    C: Credentials,
    F: FnMut() -> Result<ArchiveClient<T, C>, ClientError>,
{
    pub fn new(config: PersistentConfig, connect: F) -> Result<Self, ClientError> {
        if (config.position != PersistentConfig::FROM_START
            && (config.position < 0 || config.position % 32 != 0))
            || config.timeout.is_zero()
            || Instant::now().checked_add(config.retry_delay).is_none()
        {
            return Err(ClientError::Protocol(
                "invalid persistent subscription configuration",
            ));
        }
        if let Some(destinations) = &config.merge {
            validate_destinations(destinations)?;
        }
        Ok(Self {
            position: config.position,
            config,
            connect,
            delivery: None,
            retry_after: Instant::now(),
        })
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    pub fn poll(
        &mut self,
        consume: impl FnMut(i64, &[u8]) -> bool,
    ) -> Result<SubscriptionPoll, ClientError> {
        if self.delivery.is_none() {
            if Instant::now() < self.retry_after {
                return Ok(SubscriptionPoll::Reconnecting);
            }
            match (self.connect)() {
                Ok(client) => {
                    self.delivery = Some(ReplayMerge::delivery(
                        client,
                        &self.config,
                        self.position,
                        true,
                    ));
                }
                Err(
                    ClientError::Disconnected | ClientError::Timeout | ClientError::Transport(_),
                ) => {
                    self.retry_after = Instant::now() + self.config.retry_delay;
                    return Ok(SubscriptionPoll::Reconnecting);
                }
                Err(error) => return Err(error),
            }
        }
        let delivery = self.delivery.as_mut().expect("delivery connected");
        let result = if matches!(delivery.state, State::End) {
            if Instant::now() < self.retry_after {
                return Ok(SubscriptionPoll::Exhausted);
            }
            delivery
                .refresh_descriptor(&self.config.replay_channel)
                .and_then(|()| delivery.poll(consume))
        } else {
            delivery.poll(consume)
        };
        self.position = delivery.position();
        if matches!(
            result,
            Err(ClientError::Disconnected | ClientError::Timeout)
        ) {
            self.delivery = None;
            self.retry_after = Instant::now() + self.config.retry_delay;
            return Ok(SubscriptionPoll::Reconnecting);
        }
        if matches!(result, Ok(SubscriptionPoll::Exhausted)) {
            self.retry_after = Instant::now() + self.config.retry_delay;
        }
        result
    }
}

fn validate_destinations(config: &MergeDestinations) -> Result<(), ClientError> {
    if !(udp_destination(&config.replay_destination)
        || wildcard_endpoint(&config.replay_destination))
        || !(udp_destination(&config.live_destination)
            || (wildcard_endpoint(&config.live_destination)
                && config
                    .live_destination
                    .split_once('?')
                    .is_some_and(|(_, query)| {
                        query.split('|').any(|part| part.starts_with("control="))
                    })))
        || config.replay_destination == config.live_destination
    {
        Err(ClientError::Protocol(
            "merge requires distinct UDP destinations and a control address for an ephemeral live endpoint",
        ))
    } else {
        Ok(())
    }
}

fn wildcard_endpoint(channel: &str) -> bool {
    channel.strip_prefix("aeron:udp?").is_some_and(|query| {
        query.split('|').any(|part| {
            part.strip_prefix("endpoint=")
                .is_some_and(|endpoint| endpoint.ends_with(":0"))
        })
    })
}

pub(crate) fn udp_destination(channel: &str) -> bool {
    channel.strip_prefix("aeron:udp?").is_some_and(|query| {
        query.split('|').any(|part| {
            part.strip_prefix("endpoint=")
                .is_some_and(|endpoint| !endpoint.is_empty() && !endpoint.ends_with(":0"))
        })
    })
}

pub(crate) fn parameter(channel: &str, target: &str, value: &str) -> String {
    let (media, query) = channel.split_once('?').unwrap_or((channel, ""));
    let mut channel = format!("{media}?{target}={value}");
    for part in query.split('|').filter(|part| !part.is_empty()) {
        if part.split_once('=').is_some_and(|(key, _)| key != target) {
            channel.push('|');
            channel.push_str(part);
        }
    }
    channel
}

pub(crate) fn merge_replay_channel(channel: &str, session: i32) -> String {
    let channel = parameter(channel, "session-id", &session.to_string());
    let channel = parameter(&channel, "linger", "0");
    parameter(&channel, "eos", "false")
}

fn end_position(position: i64, block: &[u8]) -> Result<i64, ()> {
    let header = FrameHeader::read(block).map_err(|_| ())?;
    let length = if header.kind == FrameKind::Padding {
        header.aligned_length().map_err(|_| ())?
    } else {
        block.len()
    };
    position.checked_add(length as i64).ok_or(())
}
