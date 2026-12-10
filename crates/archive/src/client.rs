//! Caller-driven Aeron Archive client with one outstanding command.

mod request;
pub(crate) mod subscription;

pub use subscription::{
    MergeDestinations, PersistentConfig, PersistentSubscription, ReplayMerge, ReplayMergeConfig,
    SubscriptionPoll,
};

pub use request::{PositionKind, ReplicationParams, Request, SourceLocation};

use std::io;
use std::time::{Duration, Instant};

use aerolith_codec::{ARCHIVE_SCHEMA_ID, HEADER_LENGTH, Header, Message, encode, template};

use crate::storage::{RecordingDescriptor, RecordingId, RecordingSpec};
use crate::transport::OfferOutcome;

const CAPACITY: usize = 8192;
const VERSION: i64 = (1 << 16) | (12 << 8);
const NULL: i64 = -1;

/// Owns driver resources for a client. All operations are called by its owner.
pub trait ClientTransport {
    fn drive(&mut self) -> io::Result<()>;
    /// Allocate an ID unique among clients sharing the driver.
    fn next_correlation(&mut self) -> io::Result<i64>;
    fn subscribe(&mut self, channel: &str, stream: i32) -> io::Result<i64>;
    fn publish(&mut self, channel: &str, stream: i32) -> io::Result<i64>;
    fn offer(&mut self, publication: i64, message: &[u8]) -> io::Result<OfferOutcome>;
    /// Receive one complete assembled message. Return its byte length.
    fn receive(&mut self, subscription: i64, output: &mut [u8]) -> io::Result<Option<usize>>;
    fn response_connected(&mut self, subscription: i64) -> io::Result<bool>;
    fn close_publication(&mut self, publication: i64) -> io::Result<()>;
    fn close_subscription(&mut self, subscription: i64) -> io::Result<()>;
}

/// Start a replay associated with a pre-registered response-mode subscription.
pub struct ResponseReplay<'a> {
    pub id: RecordingId,
    pub position: i64,
    pub length: i64,
    pub stream: i32,
    pub channel: &'a str,
    pub subscription: i64,
    pub token: i64,
    pub file_io_limit: Option<i32>,
}

pub struct ClientConfig {
    pub request_channel: String,
    pub request_stream: i32,
    pub response_channel: String,
    pub response_stream: i32,
    pub timeout: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            request_channel: "aeron:ipc".into(),
            request_stream: 10,
            response_channel: "aeron:ipc".into(),
            response_stream: 20,
            timeout: Duration::from_secs(5),
        }
    }
}

/// Credentials are sent on the configured transport. The client keeps only
/// the encoded pending request and releases it after the driver accepts it.
pub trait Credentials {
    fn initial(&mut self) -> &[u8];
    fn challenge(&mut self, challenge: &[u8]) -> &[u8];
}

impl Credentials for () {
    fn initial(&mut self) -> &[u8] {
        &[]
    }
    fn challenge(&mut self, _: &[u8]) -> &[u8] {
        &[]
    }
}

#[derive(Debug)]
pub enum ClientError {
    Transport(io::Error),
    Rejected(Rejection),
    Protocol(&'static str),
    Busy,
    /// A successfully offered mutation may have taken effect before a timeout.
    Timeout,
    Disconnected,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(error) => write!(output, "archive client transport: {error}"),
            Self::Rejected(error) => write!(
                output,
                "archive rejected request ({}): {}",
                error.code, error.message
            ),
            Self::Protocol(message) => output.write_str(message),
            Self::Busy => output.write_str("archive client already has an outstanding request"),
            Self::Timeout => output.write_str("archive client request timed out"),
            Self::Disconnected => output.write_str("archive client is disconnected"),
        }
    }
}
impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(error) => Some(error),
            _ => None,
        }
    }
}
impl From<io::Error> for ClientError {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}

#[derive(Debug)]
pub struct Rejection {
    pub session: i64,
    pub correlation: i64,
    pub code: i64,
    pub message: String,
}

#[derive(Debug)]
pub struct RecordingSignal {
    pub correlation: i64,
    pub recording: RecordingId,
    pub subscription: i64,
    pub position: i64,
    pub signal: i32,
}

#[derive(Debug)]
pub enum Event {
    Connected {
        session: i64,
        archive_id: Option<i64>,
    },
    Response {
        correlation: i64,
        relevant_id: i64,
    },
    Rejected(Rejection),
    Recording {
        correlation: i64,
        descriptor: RecordingDescriptor,
        last: bool,
    },
    Subscription {
        correlation: i64,
        subscription: i64,
        stream: i32,
        channel: String,
        last: bool,
    },
    ListingEnd {
        correlation: i64,
        next_id: Option<i64>,
    },
    Signal(RecordingSignal),
    Closed,
}

#[derive(Clone, Copy)]
enum Awaiting {
    Connect,
    ArchiveId,
    Activate(Option<i64>),
    Command,
    Recordings(u32),
    Subscriptions(u32),
    Close,
}

struct Pending {
    correlation: i64,
    awaiting: Awaiting,
    deadline: Instant,
    outbound: Option<Vec<u8>>,
}

/// Polling never sleeps and consumes at most one response per call. Transport I/O
/// and credential callbacks run on the caller. Drop releases owned endpoints.
pub struct ArchiveClient<T: ClientTransport, C: Credentials = ()> {
    transport: T,
    credentials: C,
    publication: i64,
    alternate_publication: Option<i64>,
    request_channel: String,
    request_stream: i32,
    subscription: i64,
    session: Option<i64>,
    timeout: Duration,
    pending: Option<Pending>,
    connected: bool,
    closed: bool,
    inbound: Box<[u8; CAPACITY]>,
}

impl<T: ClientTransport, C: Credentials> ArchiveClient<T, C> {
    pub fn connect(
        mut transport: T,
        mut credentials: C,
        config: ClientConfig,
    ) -> Result<Self, ClientError> {
        if config.timeout.is_zero() || Instant::now().checked_add(config.timeout).is_none() {
            return Err(ClientError::Protocol("invalid client timeout"));
        }
        let correlation = transport.next_correlation()?;
        let initial = wire(
            58,
            &[correlation, i64::from(config.response_stream), VERSION],
            &[
                config.response_channel.as_bytes(),
                credentials.initial(),
                b"aerolith",
            ],
        )?;
        let subscription = transport.subscribe(&config.response_channel, config.response_stream)?;
        let request_channel = if crate::recording::control::response_mode(&config.response_channel)
        {
            crate::recording::control::bind_response_channel(&config.request_channel, subscription)
        } else {
            config.request_channel.clone()
        };
        let publication = match transport.publish(&request_channel, config.request_stream) {
            Ok(publication) => publication,
            Err(error) => {
                let _ = transport.close_subscription(subscription);
                return Err(error.into());
            }
        };
        Ok(Self {
            transport,
            credentials,
            publication,
            alternate_publication: None,
            request_channel: config.request_channel,
            request_stream: config.request_stream,
            subscription,
            session: None,
            timeout: config.timeout,
            connected: false,
            closed: false,
            inbound: Box::new([0; CAPACITY]),
            pending: Some(Pending {
                correlation,
                awaiting: Awaiting::Connect,
                deadline: Instant::now() + config.timeout,
                outbound: Some(initial),
            }),
        })
    }

    pub fn begin(&mut self, request: Request<'_>) -> Result<i64, ClientError> {
        self.begin_with_file_io_limit(request, None)
    }

    pub(crate) fn begin_with_file_io_limit(
        &mut self,
        request: Request<'_>,
        file_io_limit: Option<i32>,
    ) -> Result<i64, ClientError> {
        if !self.connected || self.closed {
            return Err(ClientError::Disconnected);
        }
        if self.pending.is_some() {
            return Err(ClientError::Busy);
        }
        let session = self.session.expect("connected session");
        let correlation = self.next_correlation()?;
        let prefix = [session, correlation];
        let (bytes, awaiting) = request.encode(prefix, file_io_limit)?;
        self.queue(correlation, awaiting, bytes);
        Ok(correlation)
    }

    pub fn begin_response_replay(
        &mut self,
        replay: ResponseReplay<'_>,
    ) -> Result<i64, ClientError> {
        if !self.connected || self.closed {
            return Err(ClientError::Disconnected);
        }
        if self.pending.is_some() {
            return Err(ClientError::Busy);
        }
        if !crate::recording::control::response_mode(replay.channel) || replay.token == NULL {
            return Err(ClientError::Protocol(
                "response replay requires a token and response-mode channel",
            ));
        }
        let session = self.session.expect("connected session");
        let correlation = self.next_correlation()?;
        let bytes = wire(
            6,
            &[
                session,
                correlation,
                replay.id.0,
                replay.position,
                replay.length,
                i64::from(replay.stream),
                replay.file_io_limit.map_or(NULL, i64::from),
                replay.token,
            ],
            &[replay.channel.as_bytes()],
        )?;
        let channel = crate::recording::control::bind_response_channel(
            &self.request_channel,
            replay.subscription,
        );
        self.alternate_publication = Some(self.transport.publish(&channel, self.request_stream)?);
        self.queue(correlation, Awaiting::Command, bytes);
        Ok(correlation)
    }

    pub fn begin_close(&mut self) -> Result<(), ClientError> {
        if !self.connected || self.closed {
            return Err(ClientError::Disconnected);
        }
        if self.pending.is_some() {
            return Err(ClientError::Busy);
        }
        let bytes = wire(3, &[self.session.expect("connected session")], &[])?;
        self.queue(0, Awaiting::Close, bytes);
        Ok(())
    }

    pub fn poll(&mut self) -> Result<Option<Event>, ClientError> {
        if self.closed {
            return Ok(None);
        }
        let result = self.poll_inner();
        let cleanup = if (self.pending.is_none() || result.is_err())
            && let Some(publication) = self.alternate_publication.take()
        {
            self.transport.close_publication(publication)
        } else {
            Ok(())
        };
        if result.is_err() || cleanup.is_err() {
            self.closed = true;
            self.pending = None;
        }
        result.and_then(|event| cleanup.map(|()| event).map_err(ClientError::from))
    }

    fn poll_inner(&mut self) -> Result<Option<Event>, ClientError> {
        self.transport.drive()?;
        if let Some(pending) = &mut self.pending {
            if Instant::now() >= pending.deadline {
                return Err(ClientError::Timeout);
            }
            if let Some(bytes) = &pending.outbound {
                match self.transport.offer(
                    self.alternate_publication.unwrap_or(self.publication),
                    bytes,
                )? {
                    OfferOutcome::Published => {
                        pending.outbound = None;
                        match pending.awaiting {
                            Awaiting::Close => {
                                self.closed = true;
                                self.pending = None;
                                return Ok(Some(Event::Closed));
                            }
                            Awaiting::Activate(archive_id) => {
                                self.connected = true;
                                self.pending = None;
                                return Ok(Some(Event::Connected {
                                    session: self.session.expect("authenticated session"),
                                    archive_id,
                                }));
                            }
                            _ => {}
                        }
                    }
                    OfferOutcome::Closed | OfferOutcome::MaxPositionExceeded => {
                        return Err(ClientError::Disconnected);
                    }
                    OfferOutcome::BackPressured
                    | OfferOutcome::AdminAction
                    | OfferOutcome::NotConnected => {}
                }
            }
        }
        let Some(size) = self
            .transport
            .receive(self.subscription, self.inbound.as_mut_slice())?
        else {
            if self.connected && !self.transport.response_connected(self.subscription)? {
                return Err(ClientError::Disconnected);
            }
            return Ok(None);
        };
        let bytes = self
            .inbound
            .get(..size)
            .ok_or(ClientError::Protocol("invalid control message length"))?;
        let Some(message) = decode_response(bytes)? else {
            return Ok(None);
        };
        let number = |index| message.fixed(index).unwrap_or(NULL);
        let (session, correlation) = (number(0), number(1));
        if self.session.is_some_and(|id| id != session) {
            return Ok(None);
        }
        if message.header().template_id == 24 {
            return Ok(Some(Event::Signal(RecordingSignal {
                correlation,
                recording: RecordingId(number(2)),
                subscription: number(3),
                position: number(4),
                signal: number(5) as i32,
            })));
        }
        let Some(pending) = &mut self.pending else {
            return if self.session.is_some() && message.header().template_id == 1 && number(3) == 1
            {
                Ok(Some(Event::Rejected(rejection(&message))))
            } else {
                Ok(None)
            };
        };
        if pending.correlation != correlation || pending.outbound.is_some() {
            return if self.session.is_some()
                && message.header().template_id == 1
                && number(3) == 1
                && correlation != pending.correlation
            {
                Ok(Some(Event::Rejected(rejection(&message))))
            } else {
                Ok(None)
            };
        }
        match (message.header().template_id, pending.awaiting) {
            (59, Awaiting::Connect) => {
                let challenge = message.variable().next().flatten().unwrap_or_default();
                let next = self.transport.next_correlation()?;
                let bytes = wire(
                    60,
                    &[session, next],
                    &[self.credentials.challenge(challenge)],
                )?;
                self.session = Some(session);
                pending.correlation = next;
                pending.outbound = Some(bytes);
            }
            (1, Awaiting::Connect) if number(3) == 0 => {
                let version = number(4);
                if version >> 16 != VERSION >> 16 {
                    return Err(ClientError::Protocol(
                        "unsupported Archive protocol major version",
                    ));
                }
                self.session = Some(session);
                let next = self.next_correlation()?;
                if version >= ((1 << 16) | (11 << 8)) {
                    self.queue_handshake(
                        next,
                        Awaiting::ArchiveId,
                        wire(68, &[session, next], &[])?,
                    );
                } else {
                    self.queue_handshake(
                        next,
                        Awaiting::Activate(None),
                        wire(61, &[session, next], &[])?,
                    );
                }
            }
            (1, Awaiting::ArchiveId) if number(3) == 0 => {
                let archive_id = number(2);
                let next = self.next_correlation()?;
                self.queue_handshake(
                    next,
                    Awaiting::Activate(Some(archive_id)),
                    wire(61, &[session, next], &[])?,
                );
            }
            (1, awaiting) if number(3) == 1 => {
                let error = rejection(&message);
                self.pending = None;
                self.closed = matches!(awaiting, Awaiting::Connect | Awaiting::ArchiveId);
                return Ok(Some(Event::Rejected(error)));
            }
            (1, Awaiting::Command) if number(3) == 0 => {
                self.pending = None;
                return Ok(Some(Event::Response {
                    correlation,
                    relevant_id: number(2),
                }));
            }
            (1, Awaiting::Recordings(_)) if number(3) == 2 => {
                self.pending = None;
                return Ok(Some(Event::ListingEnd {
                    correlation,
                    next_id: Some(number(2)),
                }));
            }
            (1, Awaiting::Subscriptions(_)) if number(3) == 3 => {
                self.pending = None;
                return Ok(Some(Event::ListingEnd {
                    correlation,
                    next_id: None,
                }));
            }
            (22, Awaiting::Recordings(left)) => {
                let descriptor = recording(&message)?;
                let last = left == 1;
                if last {
                    self.pending = None;
                } else {
                    pending.awaiting = Awaiting::Recordings(left - 1);
                    pending.deadline = Instant::now() + self.timeout;
                }
                return Ok(Some(Event::Recording {
                    correlation,
                    descriptor,
                    last,
                }));
            }
            (23, Awaiting::Subscriptions(left)) => {
                let channel = ascii(message.variable().next().flatten())?;
                let subscription = number(2);
                let stream = number(3) as i32;
                let last = left == 1;
                if last {
                    self.pending = None;
                } else {
                    pending.awaiting = Awaiting::Subscriptions(left - 1);
                    pending.deadline = Instant::now() + self.timeout;
                }
                return Ok(Some(Event::Subscription {
                    correlation,
                    subscription,
                    stream,
                    channel,
                    last,
                }));
            }
            (1, _) => return Err(ClientError::Protocol("unexpected Archive response code")),
            _ => {}
        }
        Ok(None)
    }

    fn next_correlation(&mut self) -> Result<i64, ClientError> {
        Ok(self.transport.next_correlation()?)
    }

    fn queue(&mut self, correlation: i64, awaiting: Awaiting, bytes: Vec<u8>) {
        self.pending = Some(Pending {
            correlation,
            awaiting,
            deadline: Instant::now() + self.timeout,
            outbound: Some(bytes),
        });
    }

    fn queue_handshake(&mut self, correlation: i64, awaiting: Awaiting, bytes: Vec<u8>) {
        let deadline = self.pending.as_ref().expect("active handshake").deadline;
        self.pending = Some(Pending {
            correlation,
            awaiting,
            deadline,
            outbound: Some(bytes),
        });
    }
}

impl<T: ClientTransport, C: Credentials> Drop for ArchiveClient<T, C> {
    fn drop(&mut self) {
        if let Some(publication) = self.alternate_publication.take() {
            let _ = self.transport.close_publication(publication);
        }
        let _ = self.transport.close_publication(self.publication);
        let _ = self.transport.close_subscription(self.subscription);
    }
}

fn wire(id: u16, fixed: &[i64], variable: &[&[u8]]) -> Result<Vec<u8>, ClientError> {
    let layout = template(ARCHIVE_SCHEMA_ID, id).expect("known command template");
    let size = variable
        .iter()
        .try_fold(8 + usize::from(layout.block_length), |size, field| {
            size.checked_add(4)?.checked_add(field.len())
        })
        .filter(|&size| size <= CAPACITY)
        .ok_or(ClientError::Protocol("oversized Archive request"))?;
    let mut bytes = vec![0; size];
    let len = encode(&mut bytes, layout, fixed, variable)
        .map_err(|_| ClientError::Protocol("invalid or oversized Archive request"))?;
    bytes.truncate(len);
    Ok(bytes)
}

fn decode_response(bytes: &[u8]) -> Result<Option<Message<'_>>, ClientError> {
    let invalid = |_| ClientError::Protocol("invalid Archive response");
    let header = Header::read(bytes).map_err(invalid)?;
    if header.schema_id != ARCHIVE_SCHEMA_ID
        || template(header.schema_id, header.template_id).is_none()
    {
        return Ok(None);
    }
    if header.template_id == 22 {
        // The Java proxy sends the catalog's stored descriptor length. Its
        // 32-byte catalog header is absent, but body alignment remains.
        let body = &bytes[HEADER_LENGTH..];
        let (message, used) = Message::decode_body(header, body).map_err(invalid)?;
        if body.len() != used
            && (body.len() - used >= 4096 || !(body.len() + 32).is_multiple_of(32))
        {
            return Err(ClientError::Protocol(
                "invalid recording descriptor padding",
            ));
        }
        return Ok(Some(message));
    }
    Message::decode(bytes).map(Some).map_err(invalid)
}

fn rejection(message: &Message<'_>) -> Rejection {
    Rejection {
        session: message.fixed(0).unwrap_or(NULL),
        correlation: message.fixed(1).unwrap_or(NULL),
        code: message.fixed(2).unwrap_or(NULL),
        message: String::from_utf8_lossy(message.variable().next().flatten().unwrap_or_default())
            .into_owned(),
    }
}

fn ascii(value: Option<&[u8]>) -> Result<String, ClientError> {
    let value = value
        .filter(|bytes| bytes.is_ascii())
        .ok_or(ClientError::Protocol("invalid Archive descriptor text"))?;
    Ok(std::str::from_utf8(value).expect("ASCII text").to_owned())
}

fn recording(message: &Message<'_>) -> Result<RecordingDescriptor, ClientError> {
    let field = |index| message.fixed(index).unwrap_or(NULL);
    let optional = |value| (value != NULL).then_some(value);
    let size = |index| {
        u32::try_from(field(index)).map_err(|_| ClientError::Protocol("invalid recording geometry"))
    };
    let mut strings = message.variable();
    Ok(RecordingDescriptor {
        id: RecordingId(field(2)),
        start_timestamp_ms: field(3),
        stop_timestamp_ms: optional(field(4)),
        stop_position: optional(field(6)),
        stream: RecordingSpec {
            start_position: field(5),
            initial_term_id: field(7) as i32,
            segment_length: size(8)?,
            term_length: size(9)?,
            mtu_length: size(10)?,
            session_id: field(11) as i32,
            stream_id: field(12) as i32,
            stripped_channel: ascii(strings.next().flatten())?,
            original_channel: ascii(strings.next().flatten())?,
            source_identity: ascii(strings.next().flatten())?,
        },
    })
}
