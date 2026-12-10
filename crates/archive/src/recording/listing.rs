//! Incremental descriptor responses with one cursor per control session.

use std::io;

use aerolith_codec::Message;

use crate::storage::{RecordingDescriptor, RecordingId};

use super::{MAX_PENDING, NULL, RecordingArchive, RecordingError, RecordingTransport};

pub(super) const LIST_RECORDINGS: u16 = 8;
pub(super) const LIST_RECORDINGS_FOR_URI: u16 = 9;
pub(super) const LIST_RECORDING: u16 = 10;
pub(super) const FIND_LAST_MATCHING: u16 = 16;
pub(super) const LIST_SUBSCRIPTIONS: u16 = 17;
const RECORDING_DESCRIPTOR: u16 = 22;
const SUBSCRIPTION_DESCRIPTOR: u16 = 23;

pub(super) struct Listing {
    correlation: i64,
    remaining: usize,
    cursor: Cursor,
}

enum Cursor {
    Recording(RecordingId),
    Recordings {
        next: Option<RecordingId>,
        filter: Option<(i32, String)>,
    },
    FindLast {
        first: RecordingId,
        last: RecordingId,
        session_id: i32,
        stream: i32,
        channel: String,
    },
    Subscriptions {
        index: usize,
        stream: Option<i32>,
        channel: String,
    },
}

impl Listing {
    pub(super) fn finished(&self) -> bool {
        self.remaining == 0
    }
}

impl<T: RecordingTransport> RecordingArchive<T> {
    pub(super) fn start_listing(&mut self, session: i64, correlation: i64, request: &Message<'_>) {
        if self.sessions[&session].listing.is_some() {
            self.reply(
                session,
                correlation,
                1,
                1,
                "active listing already in progress",
            );
            return;
        }
        let field = |index| request.fixed(index).unwrap_or(NULL);
        let id = RecordingId(field(2));
        let channel = || super::control::channel(request).map(str::to_owned);
        let (count, cursor) = match request.header().template_id {
            LIST_RECORDING => (1, Cursor::Recording(id)),
            LIST_RECORDINGS => (
                field(3),
                Cursor::Recordings {
                    next: Some(id),
                    filter: None,
                },
            ),
            LIST_RECORDINGS_FOR_URI => {
                let Some(channel) = channel() else {
                    self.reply(session, correlation, 0, 1, "invalid channel fragment");
                    return;
                };
                (
                    field(3),
                    Cursor::Recordings {
                        next: Some(id),
                        filter: Some((field(4) as i32, channel)),
                    },
                )
            }
            FIND_LAST_MATCHING => {
                let Some(channel) = channel() else {
                    self.reply(session, correlation, 0, 1, "invalid channel fragment");
                    return;
                };
                if id.0 < 0 {
                    self.reply(session, correlation, 5, 1, "negative minimum recording ID");
                    return;
                }
                (
                    1,
                    Cursor::FindLast {
                        first: id,
                        last: RecordingId(i64::MAX),
                        session_id: field(3) as i32,
                        stream: field(4) as i32,
                        channel,
                    },
                )
            }
            LIST_SUBSCRIPTIONS => {
                let (Ok(index), Some(channel), apply) =
                    (usize::try_from(id.0), channel(), field(4))
                else {
                    self.reply(
                        session,
                        correlation,
                        0,
                        1,
                        "invalid subscription listing filter",
                    );
                    return;
                };
                if !matches!(apply, 0 | 1) {
                    self.reply(session, correlation, 0, 1, "invalid stream filter flag");
                    return;
                }
                (
                    field(3),
                    Cursor::Subscriptions {
                        index,
                        stream: (apply == 1).then(|| field(5) as i32),
                        channel,
                    },
                )
            }
            _ => unreachable!("listing dispatch"),
        };
        let Ok(remaining) = usize::try_from(count) else {
            self.reply(session, correlation, 0, 1, "invalid listing count");
            return;
        };
        if remaining != 0 {
            self.sessions
                .get_mut(&session)
                .expect("live session")
                .listing = Some(Listing {
                correlation,
                remaining,
                cursor,
            });
        }
    }

    pub(super) fn poll_listings(&mut self) -> Result<usize, RecordingError> {
        let mut work = 0;
        for (&id, session) in &mut self.sessions {
            let Some(listing) = session.listing.as_mut() else {
                continue;
            };
            if session.close || listing.finished() || !session.queue.is_empty() {
                continue;
            }
            let correlation = listing.correlation;
            match &mut listing.cursor {
                Cursor::Recording(recording) => {
                    if let Some(descriptor) = self.storage.recording(*recording)? {
                        let (message, _) = descriptor_message(id, correlation, &descriptor)?;
                        session.queue.push_back(message);
                    } else {
                        session.queue.push_back(super::control::response_message(
                            id,
                            correlation,
                            recording.0,
                            2,
                            "",
                        )?);
                    }
                    listing.remaining = 0;
                }
                Cursor::Recordings { next, filter } => {
                    let entry = if let Some(from) = *next {
                        self.storage.recordings_from(from, 1).next().transpose()?
                    } else {
                        None
                    };
                    if let Some(descriptor) = entry {
                        *next = descriptor.id.0.checked_add(1).map(RecordingId);
                        if filter.as_ref().is_none_or(|(stream, channel)| {
                            descriptor.stream.stream_id == *stream
                                && descriptor.stream.original_channel.contains(channel)
                        }) {
                            let (message, encoded) =
                                descriptor_message(id, correlation, &descriptor)?;
                            session.queue.push_back(message);
                            listing.remaining = if encoded { listing.remaining - 1 } else { 0 };
                        }
                    } else {
                        session.queue.push_back(super::control::response_message(
                            id,
                            correlation,
                            next.map_or(i64::MAX, |id| id.0),
                            2,
                            "",
                        )?);
                        listing.remaining = 0;
                    }
                }
                Cursor::FindLast {
                    first,
                    last,
                    session_id,
                    stream,
                    channel,
                } => {
                    let entry = self.storage.latest_in_range(*first, *last)?;
                    let found = if let Some(descriptor) = entry {
                        *last = RecordingId(descriptor.id.0 - 1);
                        (descriptor.stream.session_id == *session_id
                            && descriptor.stream.stream_id == *stream
                            && descriptor
                                .stream
                                .original_channel
                                .contains(channel.as_str()))
                        .then_some(descriptor.id.0)
                    } else {
                        Some(NULL)
                    };
                    if let Some(result) = found {
                        session.queue.push_back(super::control::response_message(
                            id,
                            correlation,
                            result,
                            0,
                            "",
                        )?);
                        listing.remaining = 0;
                    }
                }
                Cursor::Subscriptions {
                    index,
                    stream,
                    channel,
                } => {
                    let entry = self
                        .subscriptions
                        .iter()
                        .filter(|(_, spec)| !spec.retiring)
                        .nth(*index);
                    if let Some((&subscription, spec)) = entry {
                        *index += 1;
                        if spec.announced
                            && stream.is_none_or(|stream| stream == spec.stream_id)
                            && spec.stripped.contains(channel.as_str())
                        {
                            session.queue.push_back(super::control::encode_control(
                                SUBSCRIPTION_DESCRIPTOR,
                                &[id, correlation, subscription, i64::from(spec.stream_id)],
                                &[spec.stripped.as_bytes()],
                            )?);
                            listing.remaining -= 1;
                        }
                    } else {
                        session.queue.push_back(super::control::response_message(
                            id,
                            correlation,
                            NULL,
                            3,
                            "",
                        )?);
                        listing.remaining = 0;
                    }
                }
            }
            debug_assert!(session.queue.len() <= MAX_PENDING);
            work += 1;
        }
        Ok(work)
    }
}

fn descriptor_message(
    session: i64,
    correlation: i64,
    entry: &RecordingDescriptor,
) -> Result<(Vec<u8>, bool), RecordingError> {
    let stream = &entry.stream;
    match super::control::encode_control(
        RECORDING_DESCRIPTOR,
        &[
            session,
            correlation,
            entry.id.0,
            entry.start_timestamp_ms,
            entry.stop_timestamp_ms.unwrap_or(NULL),
            stream.start_position,
            entry.stop_position.unwrap_or(NULL),
            i64::from(stream.initial_term_id),
            i64::from(stream.segment_length),
            i64::from(stream.term_length),
            i64::from(stream.mtu_length),
            i64::from(stream.session_id),
            i64::from(stream.stream_id),
        ],
        &[
            stream.stripped_channel.as_bytes(),
            stream.original_channel.as_bytes(),
            stream.source_identity.as_bytes(),
        ],
    ) {
        Ok(bytes) => Ok((bytes, true)),
        Err(RecordingError::Transport(error)) if error.kind() == io::ErrorKind::InvalidData => {
            Ok((
                super::control::response_message(
                    session,
                    correlation,
                    0,
                    1,
                    "recording descriptor exceeds control message capacity",
                )?,
                false,
            ))
        }
        Err(error) => Err(error),
    }
}
