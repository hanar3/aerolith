//! Typed commands encode against the pinned Archive schema.

use super::{Awaiting, ClientError, NULL, wire};
use crate::storage::RecordingId;

pub enum SourceLocation {
    Local,
    Remote,
}
pub enum PositionKind {
    Start,
    Active,
    Stop,
    Maximum,
}

/// Source and destination settings for an archive-to-archive replay.
#[derive(Default)]
pub struct ReplicationParams<'a> {
    pub destination: Option<RecordingId>,
    pub stop_position: Option<i64>,
    pub replay_channel: &'a str,
    pub response_channel: &'a str,
    pub credentials: &'a [u8],
}

pub enum Request<'a> {
    StartRecording {
        channel: &'a str,
        stream: i32,
        source: SourceLocation,
        auto_stop: bool,
    },
    ExtendRecording {
        id: RecordingId,
        channel: &'a str,
        stream: i32,
        source: SourceLocation,
        auto_stop: bool,
    },
    StopRecording {
        subscription: i64,
    },
    StopRecordingById {
        id: RecordingId,
    },
    StopRecordingByChannel {
        stream: i32,
        channel: &'a str,
    },
    RecordingPosition {
        id: RecordingId,
        kind: PositionKind,
    },
    ListRecording {
        id: RecordingId,
    },
    ListRecordings {
        from: RecordingId,
        count: u32,
        filter: Option<(i32, &'a str)>,
    },
    FindLastMatching {
        from: RecordingId,
        session_id: i32,
        stream: i32,
        channel: &'a str,
    },
    ListSubscriptions {
        from: u32,
        count: u32,
        stream: Option<i32>,
        channel: &'a str,
    },
    Replay {
        id: RecordingId,
        position: i64,
        length: i64,
        channel: &'a str,
        stream: i32,
        counter: Option<i32>,
    },
    UpdateChannel {
        id: RecordingId,
        channel: &'a str,
    },
    Truncate {
        id: RecordingId,
        position: i64,
    },
    DetachSegments {
        id: RecordingId,
        position: i64,
    },
    DeleteDetachedSegments {
        id: RecordingId,
    },
    PurgeSegments {
        id: RecordingId,
        position: i64,
    },
    AttachSegments {
        id: RecordingId,
    },
    MigrateSegments {
        source: RecordingId,
        destination: RecordingId,
    },
    PurgeRecording {
        id: RecordingId,
    },
    Replicate {
        source: RecordingId,
        source_channel: &'a str,
        source_stream: i32,
        params: ReplicationParams<'a>,
    },
    StopReplication {
        id: i64,
    },
    ReplayToken {
        id: RecordingId,
    },
    StopReplay {
        replay: i64,
    },
    StopAllReplays {
        recording: Option<RecordingId>,
    },
}

impl Request<'_> {
    pub(super) fn encode(
        self,
        [session, correlation]: [i64; 2],
        file_io_limit: Option<i32>,
    ) -> Result<(Vec<u8>, Awaiting), ClientError> {
        let command = |id, fields: &[i64], variables: &[&[u8]]| {
            Ok((wire(id, fields, variables)?, Awaiting::Command))
        };
        let positive_count = |count| {
            if count == 0 || count > i32::MAX as u32 {
                return Err(ClientError::Protocol("listing count is out of range"));
            }
            Ok(i64::from(count))
        };
        match self {
            Self::StartRecording {
                channel,
                stream,
                source,
                auto_stop,
            } => command(
                63,
                &[
                    session,
                    correlation,
                    i64::from(stream),
                    i64::from(matches!(source, SourceLocation::Remote)),
                    i64::from(auto_stop),
                ],
                &[channel.as_bytes()],
            ),
            Self::ExtendRecording {
                id,
                channel,
                stream,
                source,
                auto_stop,
            } => command(
                64,
                &[
                    session,
                    correlation,
                    id.0,
                    i64::from(stream),
                    i64::from(matches!(source, SourceLocation::Remote)),
                    i64::from(auto_stop),
                ],
                &[channel.as_bytes()],
            ),
            Self::StopRecording { subscription } => {
                command(14, &[session, correlation, subscription], &[])
            }
            Self::StopRecordingById { id } => command(65, &[session, correlation, id.0], &[]),
            Self::StopRecordingByChannel { stream, channel } => command(
                5,
                &[session, correlation, i64::from(stream)],
                &[channel.as_bytes()],
            ),
            Self::RecordingPosition { id, kind } => command(
                match kind {
                    PositionKind::Start => 52,
                    PositionKind::Active => 12,
                    PositionKind::Stop => 15,
                    PositionKind::Maximum => 67,
                },
                &[session, correlation, id.0],
                &[],
            ),
            Self::ListRecording { id } => Ok((
                wire(10, &[session, correlation, id.0], &[])?,
                Awaiting::Recordings(1),
            )),
            Self::ListRecordings {
                from,
                count,
                filter,
            } => {
                let size = positive_count(count)?;
                let bytes = if let Some((stream, channel)) = filter {
                    wire(
                        9,
                        &[session, correlation, from.0, size, i64::from(stream)],
                        &[channel.as_bytes()],
                    )?
                } else {
                    wire(8, &[session, correlation, from.0, size], &[])?
                };
                Ok((bytes, Awaiting::Recordings(count)))
            }
            Self::FindLastMatching {
                from,
                session_id,
                stream,
                channel,
            } => command(
                16,
                &[
                    session,
                    correlation,
                    from.0,
                    i64::from(session_id),
                    i64::from(stream),
                ],
                &[channel.as_bytes()],
            ),
            Self::ListSubscriptions {
                from,
                count,
                stream,
                channel,
            } => Ok((
                wire(
                    17,
                    &[
                        session,
                        correlation,
                        i64::from(from),
                        positive_count(count)?,
                        i64::from(stream.is_some()),
                        i64::from(stream.unwrap_or_default()),
                    ],
                    &[channel.as_bytes()],
                )?,
                Awaiting::Subscriptions(count),
            )),
            Self::Replay {
                id,
                position,
                length,
                channel,
                stream,
                counter,
            } => {
                if crate::recording::control::response_mode(channel) {
                    return Err(ClientError::Protocol(
                        "the Rust client requires a fixed replay channel",
                    ));
                }
                if let Some(counter) = counter {
                    command(
                        18,
                        &[
                            session,
                            correlation,
                            id.0,
                            position,
                            length,
                            i64::from(counter),
                            i64::from(stream),
                            file_io_limit.map_or(NULL, i64::from),
                            NULL,
                        ],
                        &[channel.as_bytes()],
                    )
                } else {
                    command(
                        6,
                        &[
                            session,
                            correlation,
                            id.0,
                            position,
                            length,
                            i64::from(stream),
                            file_io_limit.map_or(NULL, i64::from),
                            NULL,
                        ],
                        &[channel.as_bytes()],
                    )
                }
            }
            Self::UpdateChannel { id, channel } => {
                command(107, &[session, correlation, id.0], &[channel.as_bytes()])
            }
            Self::Truncate { id, position } => {
                command(13, &[session, correlation, id.0, position], &[])
            }
            Self::DetachSegments { id, position } => {
                command(53, &[session, correlation, id.0, position], &[])
            }
            Self::DeleteDetachedSegments { id } => command(54, &[session, correlation, id.0], &[]),
            Self::PurgeSegments { id, position } => {
                command(55, &[session, correlation, id.0, position], &[])
            }
            Self::AttachSegments { id } => command(56, &[session, correlation, id.0], &[]),
            Self::MigrateSegments {
                source,
                destination,
            } => command(57, &[session, correlation, source.0, destination.0], &[]),
            Self::PurgeRecording { id } => command(104, &[session, correlation, id.0], &[]),
            Self::Replicate {
                source,
                source_channel,
                source_stream,
                params,
            } => command(
                66,
                &[
                    session,
                    correlation,
                    source.0,
                    params.destination.map_or(NULL, |id| id.0),
                    params.stop_position.unwrap_or(NULL),
                    NULL,
                    NULL,
                    i64::from(source_stream),
                    NULL,
                    NULL,
                ],
                &[
                    source_channel.as_bytes(),
                    b"",
                    params.replay_channel.as_bytes(),
                    params.credentials,
                    params.response_channel.as_bytes(),
                ],
            ),
            Self::StopReplication { id } => command(51, &[session, correlation, id], &[]),
            Self::ReplayToken { id } => command(105, &[session, correlation, id.0], &[]),
            Self::StopReplay { replay } => command(7, &[session, correlation, replay], &[]),
            Self::StopAllReplays { recording } => command(
                19,
                &[session, correlation, recording.map_or(NULL, |id| id.0)],
                &[],
            ),
        }
    }
}
