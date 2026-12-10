//! Archive control commands for history edits.

use crate::storage::{RecordingId, StorageError};

use super::{NULL, RecordingArchive, RecordingError, RecordingTransport};

pub(super) const TRUNCATE: u16 = 13;
pub(super) const DETACH: u16 = 53;
pub(super) const DELETE_DETACHED: u16 = 54;
pub(super) const PURGE_SEGMENTS: u16 = 55;
pub(super) const ATTACH: u16 = 56;
pub(super) const MIGRATE: u16 = 57;
pub(super) const PURGE_RECORDING: u16 = 104;

impl<T: RecordingTransport> RecordingArchive<T> {
    pub(super) fn edit_history(
        &mut self,
        session: i64,
        correlation: i64,
        template: u16,
        id: RecordingId,
        position: i64,
    ) -> Result<(), RecordingError> {
        let destination = RecordingId(position);
        if self.replications.iter().any(|replication| {
            replication.targets(id) || (template == MIGRATE && replication.targets(destination))
        }) {
            self.reply(
                session,
                correlation,
                2,
                1,
                "recording has an active replication",
            );
            return Ok(());
        }
        if (template == PURGE_RECORDING
            && (self.replays.iter().any(|replay| replay.covers(id))
                || self
                    .subscriptions
                    .values()
                    .any(|sub| sub.extension == Some(id) && !sub.retiring)))
            || (template == MIGRATE
                && self
                    .replays
                    .iter()
                    .any(|replay| replay.covers(id) || replay.covers(destination)))
            || (matches!(template, DETACH | PURGE_SEGMENTS)
                && self
                    .replays
                    .iter()
                    .any(|replay| replay.before(id, position)))
        {
            self.reply(
                session,
                correlation,
                if template == PURGE_RECORDING { 2 } else { 0 },
                1,
                "recording range is in use by replay or extension",
            );
            return Ok(());
        }
        let result = match template {
            TRUNCATE => self.storage.truncate_recording(id, position),
            DETACH => self.storage.detach_segments(id, position).map(|()| 0),
            DELETE_DETACHED => self.storage.delete_detached_segments(id),
            PURGE_SEGMENTS => self.storage.purge_segments(id, position),
            ATTACH => self.storage.attach_segments(id),
            MIGRATE => self.storage.migrate_segments(id, destination),
            PURGE_RECORDING => self.storage.purge_recording(id),
            _ => unreachable!("history dispatch"),
        };
        match result {
            Ok(count) => {
                if template == TRUNCATE {
                    // Replays and the file mutation share this owner. No replay can
                    // run between the edit and the removal of its cached cursor.
                    self.stop_all_replays(id)?;
                }
                let relevant = if template == DETACH {
                    NULL
                } else {
                    count as i64
                };
                self.reply(session, correlation, relevant, 0, "");
                if matches!(
                    template,
                    TRUNCATE | DELETE_DETACHED | PURGE_SEGMENTS | PURGE_RECORDING
                ) || (template == MIGRATE && count != 0)
                {
                    self.delete_signal(session, correlation, id);
                }
            }
            Err(error) => {
                if template == TRUNCATE
                    && matches!(error, StorageError::Io(_) | StorageError::Corrupt { .. })
                {
                    self.stop_all_replays(id)?;
                }
                let code = match error {
                    StorageError::UnknownRecording(_) => 5,
                    StorageError::RecordingActive(_) => 2,
                    StorageError::InvalidPosition(_) if template == TRUNCATE => 16,
                    _ => 0,
                };
                self.reply(session, correlation, code, 1, &error.to_string());
            }
        }
        Ok(())
    }
}
