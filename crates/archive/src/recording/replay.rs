//! Replay owns its disk cursor, publication and bounded scratch for one recording.

use std::io;
use std::time::Instant;

use aerolith_codec::frame::FRAME_ALIGNMENT;

use crate::storage::{ArchiveStorage, RecordingId, SegmentCursor};
use crate::transport::{OfferOutcome, ReplayForwarder, ReplayPublication};

use super::{NULL, RecordingArchive, RecordingError, RecordingTransport};

const ALL_AND_STOP: i64 = -2;
const UNKNOWN_RECORDING: i64 = 5;
const MAX_REPLAYS: i64 = 7;
const EMPTY_RECORDING: i64 = 15;
const INVALID_POSITION: i64 = 16;

#[derive(Debug)]
pub struct ReplayPublicationSpec<'a> {
    pub channel: &'a str,
    pub stream_id: i32,
    pub position: i64,
    pub initial_term_id: i32,
    pub term_length: u32,
    pub mtu_length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayCounter {
    pub registration_id: i64,
    pub position: i64,
    pub active: bool,
}

/// Replay capability of a transport. Registration and connection are
/// polled separately so the archive can return the session ID before subscription.
pub trait ReplayTransport {
    /// Request an exclusive publication seeded at the recording's position.
    /// Return a transport-local registration identifier.
    fn open_replay(&mut self, spec: &ReplayPublicationSpec<'_>) -> io::Result<i64>;

    /// Return the driver's publication session ID when registration completes.
    fn replay_ready(&mut self, publication: i64) -> io::Result<Option<i32>>;
    /// Report whether the publication has a subscriber.
    fn replay_connected(&mut self, publication: i64) -> io::Result<bool>;
    /// Publish aligned data frames, preserving flags and reserved values.
    /// A transient outcome must leave the supplied frames unpublished.
    fn offer_replay_block(&mut self, publication: i64, block: &[u8]) -> io::Result<OfferOutcome>;
    /// Append padding for a payload of `length` bytes, excluding the header.
    fn offer_replay_padding(&mut self, publication: i64, length: usize)
    -> io::Result<OfferOutcome>;
    /// Close the publication or cancel its pending registration.
    fn remove_replay(&mut self, publication: i64) -> io::Result<()>;
    /// Read a coherent counter value and registration identity, if available.
    fn replay_counter(&mut self, id: i32) -> io::Result<Option<ReplayCounter>>;
}

pub(super) struct Request<'a> {
    pub session: i64,
    pub correlation: i64,
    pub id: RecordingId,
    pub position: i64,
    pub length: i64,
    pub channel: Option<&'a str>,
    pub stream_id: i32,
    pub file_io_limit: i32,
    pub counter_id: Option<i32>,
}

struct Bound {
    id: i32,
    registration_id: i64,
    position: i64,
    retired: bool,
}

#[derive(Clone, Copy)]
enum Publication {
    Registering { prefix: u32 },
    Waiting { session_id: i64 },
    Replaying { session_id: i64 },
}

impl Publication {
    fn session_id(self) -> Option<i64> {
        match self {
            Self::Registering { .. } => None,
            Self::Waiting { session_id } | Self::Replaying { session_id } => Some(session_id),
        }
    }
}

pub(super) struct Replay {
    session: i64,
    correlation: i64,
    id: RecordingId,
    registration: i64,
    publication: Publication,
    started_at: Instant,
    connect_timeout: std::time::Duration,
    cursor: SegmentCursor,
    position: i64,
    term_length: u32,
    requested_end: i64,
    recorded_stop: Option<i64>,
    bound: Option<Bound>,
    buffer: Vec<u8>,
    pending: Option<PendingFrame>,
}

#[derive(Clone, Copy)]
struct PendingFrame {
    size: usize,
    end: i64,
}

enum Step {
    Idle,
    Progress,
    Ready(i64),
    Finished,
}

impl<T: RecordingTransport> RecordingArchive<T> {
    pub(super) fn start_replay(&mut self, request: Request<'_>) -> Result<(), RecordingError> {
        let (session, correlation) = (request.session, request.correlation);
        if self.replays.len() >= self.config.max_replays {
            self.reply(
                session,
                correlation,
                MAX_REPLAYS,
                1,
                "max concurrent replays reached",
            );
            return Ok(());
        }
        let Some(descriptor) = self.storage.recording(request.id)? else {
            self.reply(
                session,
                correlation,
                UNKNOWN_RECORDING,
                1,
                "unknown recording ID",
            );
            return Ok(());
        };
        let Some(channel) = request
            .channel
            .filter(|channel| matches!(channel.split('?').next(), Some("aeron:ipc" | "aeron:udp")))
        else {
            self.reply(session, correlation, 0, 1, "invalid replay channel");
            return Ok(());
        };
        let stream = &descriptor.stream;
        let start_position = stream.start_position;
        let position = if request.position == NULL {
            start_position
        } else {
            request.position
        };
        let stop = descriptor.stop_position;
        let Some(available) = stop.or_else(|| self.storage.recording_position(request.id)) else {
            self.reply(session, correlation, 0, 1, "recording position unavailable");
            return Ok(());
        };
        if position % FRAME_ALIGNMENT as i64 != 0 {
            self.reply(
                session,
                correlation,
                0,
                1,
                "replay position must be frame-aligned",
            );
            return Ok(());
        }
        if position < start_position
            || position > available
            || (request.position != NULL && stop == Some(position))
        {
            self.reply(
                session,
                correlation,
                INVALID_POSITION,
                1,
                "replay position is outside the recording",
            );
            return Ok(());
        }
        if request.file_io_limit > 0 && request.file_io_limit < stream.mtu_length as i32 {
            self.reply(
                session,
                correlation,
                0,
                1,
                "file I/O limit is smaller than the recording MTU",
            );
            return Ok(());
        }

        let bound = if let Some(id) = request.counter_id {
            let Some(counter) = self
                .transport
                .replay_counter(id)?
                .filter(|counter| counter.active)
            else {
                self.reply(session, correlation, 0, 1, "replay counter is unavailable");
                return Ok(());
            };
            if counter.position < position {
                self.reply(
                    session,
                    correlation,
                    INVALID_POSITION,
                    1,
                    "replay starts beyond the counter limit",
                );
                return Ok(());
            }
            Some(Bound {
                id,
                registration_id: counter.registration_id,
                position: counter.position,
                retired: false,
            })
        } else {
            None
        };

        let requested_end = match request.length {
            NULL => i64::MAX,
            ALL_AND_STOP => {
                let snapshot = bound
                    .as_ref()
                    .map_or(available, |bound| bound.position.min(available));
                if position == snapshot {
                    self.reply(
                        session,
                        correlation,
                        EMPTY_RECORDING,
                        1,
                        "replay snapshot is empty",
                    );
                    return Ok(());
                }
                snapshot
            }
            length if length >= 0 => position.saturating_add(length),
            _ => {
                self.reply(session, correlation, 0, 1, "replay length is invalid");
                return Ok(());
            }
        };

        let term_length = stream.term_length;
        let initial_term_id = stream.initial_term_id;
        let mtu_length = stream.mtu_length;
        let mut cursor = SegmentCursor::new(descriptor);
        let mut buffer = vec![0; mtu_length as usize];
        let pending = if position < available {
            match read_frame(&self.storage, &mut cursor, position, available, &mut buffer) {
                Ok(frame) => Some(frame),
                Err(error) => {
                    self.reply(
                        session,
                        correlation,
                        INVALID_POSITION,
                        1,
                        &error.to_string(),
                    );
                    return Ok(());
                }
            }
        } else {
            None
        };

        let registration = match self.transport.open_replay(&ReplayPublicationSpec {
            channel,
            stream_id: request.stream_id,
            position,
            initial_term_id,
            term_length,
            mtu_length,
        }) {
            Ok(registration) => registration,
            Err(error) => {
                self.reply(session, correlation, 0, 1, &error.to_string());
                return Ok(());
            }
        };
        let prefix = self.next_replay;
        let Some(next) = prefix.checked_add(1) else {
            self.transport.remove_replay(registration)?;
            self.reply(session, correlation, 0, 1, "replay session ID exhausted");
            return Ok(());
        };
        self.next_replay = next;
        self.replays.push(Replay {
            session,
            correlation,
            id: request.id,
            registration,
            publication: Publication::Registering { prefix },
            started_at: Instant::now(),
            connect_timeout: self.config.response_timeout,
            cursor,
            position,
            term_length,
            requested_end,
            recorded_stop: stop,
            bound,
            buffer,
            pending,
        });
        Ok(())
    }

    pub(super) fn stop_replay(&mut self, id: i64) -> Result<(), RecordingError> {
        if let Some(index) = self
            .replays
            .iter()
            .position(|entry| entry.publication.session_id() == Some(id))
        {
            self.remove_replay(index)?;
        }
        Ok(())
    }

    pub(super) fn stop_all_replays(&mut self, id: RecordingId) -> Result<(), RecordingError> {
        for index in (0..self.replays.len()).rev() {
            if id.0 == NULL || self.replays[index].id == id {
                self.remove_replay(index)?;
            }
        }
        Ok(())
    }

    pub(super) fn poll_replays(&mut self) -> Result<usize, RecordingError> {
        let mut work = 0;
        for index in (0..self.replays.len()).rev() {
            let replay = &mut self.replays[index];
            let (session, correlation) = (replay.session, replay.correlation);
            if self.sessions.get(&session).is_none_or(|entry| entry.close) {
                self.remove_replay(index)?;
                work += 1;
                continue;
            }
            match replay.step(&mut self.transport, &self.storage) {
                Ok(Step::Idle) => {}
                Ok(Step::Progress) => work += 1,
                Ok(Step::Ready(id)) => {
                    self.reply(session, correlation, id, 0, "");
                    work += 1;
                }
                Ok(Step::Finished) => {
                    self.remove_replay(index)?;
                    work += 1;
                }
                Err(error) => {
                    self.reply(session, correlation, 0, 1, &error.to_string());
                    self.remove_replay(index)?;
                    work += 1;
                }
            }
        }
        Ok(work)
    }

    fn remove_replay(&mut self, index: usize) -> Result<(), RecordingError> {
        let replay = self.replays.swap_remove(index);
        self.transport.remove_replay(replay.registration)?;
        Ok(())
    }
}

impl Replay {
    pub(super) fn covers(&self, id: RecordingId) -> bool {
        self.id == id
    }

    pub(super) fn before(&self, id: RecordingId, position: i64) -> bool {
        self.covers(id) && self.position < position
    }

    fn step(
        &mut self,
        transport: &mut impl ReplayTransport,
        storage: &ArchiveStorage,
    ) -> Result<Step, RecordingError> {
        match self.publication {
            Publication::Registering { prefix } => {
                if let Some(session) = transport.replay_ready(self.registration)? {
                    let session_id = (i64::from(prefix) << 32) | i64::from(session as u32);
                    self.publication = Publication::Waiting { session_id };
                    return Ok(Step::Ready(session_id));
                }
                return self.await_connection();
            }
            Publication::Waiting { session_id } => {
                if !transport.replay_connected(self.registration)? {
                    return self.await_connection();
                }
                self.publication = Publication::Replaying { session_id };
            }
            Publication::Replaying { .. } => {
                if !transport.replay_connected(self.registration)? {
                    return Ok(Step::Finished);
                }
            }
        }

        let available = if let Some(stop) = self.recorded_stop {
            stop
        } else if let Some(position) = storage.recording_position(self.id) {
            position
        } else {
            let stop = storage
                .recording(self.id)?
                .and_then(|entry| entry.stop_position)
                .ok_or_else(|| io::Error::other("recording stopped without a final position"))?;
            self.recorded_stop = Some(stop);
            stop
        };

        if self.position >= self.requested_end
            || self.recorded_stop.is_some_and(|stop| self.position >= stop)
        {
            return Ok(Step::Finished);
        }

        let max_available = if let Some(bound) = &mut self.bound {
            if !bound.retired {
                match transport.replay_counter(bound.id)? {
                    Some(current) if current.registration_id == bound.registration_id => {
                        bound.position = current.position;
                        bound.retired = !current.active;
                    }
                    _ => bound.retired = true,
                }
            }
            if bound.retired && self.position >= bound.position {
                return Ok(Step::Finished);
            }
            available.min(bound.position)
        } else {
            available
        };
        if self.position >= max_available {
            return Ok(Step::Idle);
        }

        let pending = match self.pending {
            Some(pending) => pending,
            None => {
                let pending = read_frame(
                    storage,
                    &mut self.cursor,
                    self.position,
                    available,
                    &mut self.buffer,
                )?;
                self.pending = Some(pending);
                pending
            }
        };
        if pending.end > max_available {
            return Ok(if self.bound.as_ref().is_some_and(|bound| bound.retired) {
                Step::Finished
            } else {
                Step::Idle
            });
        }

        let publication = DriverPublication {
            transport,
            registration: self.registration,
        };
        let mut forward = ReplayForwarder::new(publication, self.position, self.term_length)
            .map_err(io::Error::other)?;
        match forward
            .forward(&self.buffer[..pending.size])
            .map_err(io::Error::other)?
        {
            OfferOutcome::Published => {
                self.position = forward.position();
                self.pending = None;
                Ok(Step::Progress)
            }
            OfferOutcome::BackPressured | OfferOutcome::AdminAction => Ok(Step::Idle),
            OfferOutcome::NotConnected | OfferOutcome::Closed => Ok(Step::Finished),
            OfferOutcome::MaxPositionExceeded => {
                Err(io::Error::other("replay exceeded publication capacity").into())
            }
        }
    }

    fn await_connection(&self) -> Result<Step, RecordingError> {
        if self.started_at.elapsed() >= self.connect_timeout {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "replay publication did not connect",
            )
            .into());
        }
        Ok(Step::Idle)
    }
}

fn read_frame(
    storage: &ArchiveStorage,
    cursor: &mut SegmentCursor,
    position: i64,
    available: i64,
    buffer: &mut [u8],
) -> Result<PendingFrame, RecordingError> {
    let frame = storage.read_replay_frame(cursor, position, available, buffer)?;
    let length = frame.header.aligned_length().map_err(io::Error::other)? as i64;
    Ok(PendingFrame {
        size: frame.bytes.len(),
        end: position + length,
    })
}

struct DriverPublication<'a, T> {
    transport: &'a mut T,
    registration: i64,
}

impl<T: ReplayTransport> ReplayPublication for DriverPublication<'_, T> {
    type Error = io::Error;

    fn offer_block(&mut self, block: &[u8]) -> io::Result<OfferOutcome> {
        self.transport.offer_replay_block(self.registration, block)
    }

    fn append_padding(&mut self, length: usize) -> io::Result<OfferOutcome> {
        self.transport
            .offer_replay_padding(self.registration, length)
    }
}
