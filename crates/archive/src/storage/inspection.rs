//! Read-only access to an offline modern archive.

use std::path::{Path, PathBuf};

use super::{
    Catalog, Checksum, Mark, RecordingDescriptor, RecordingId, RecordingReader, StorageError,
    Verification, history::verify_reader,
};

/// A read-only inspector for a quiescent archive. It holds a shared Rust mark
/// lock and checks the upstream heartbeat. Coordinate Java startup externally
/// for the lifetime of this handle.
pub struct ArchiveInspection {
    directory: PathBuf,
    catalog: Catalog,
    _mark: Mark,
    checksum: Option<Checksum>,
}

impl ArchiveInspection {
    pub fn open(directory: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_checksum(directory, None)
    }

    pub fn open_with_checksum(
        directory: impl AsRef<Path>,
        checksum: Option<Checksum>,
    ) -> Result<Self, StorageError> {
        let directory = directory.as_ref().to_path_buf();
        if directory.join("archive-mark.lnk").try_exists()? {
            return Err(StorageError::Unsupported("separate mark-file directories"));
        }
        let mark = Mark::inspect(&directory)?;
        let catalog = Catalog::inspect(&directory, checksum)?;
        Ok(Self {
            directory,
            catalog,
            _mark: mark,
            checksum,
        })
    }

    pub fn recordings(
        &self,
    ) -> impl Iterator<Item = Result<RecordingDescriptor, StorageError>> + '_ {
        self.catalog.recordings_from(RecordingId(0), usize::MAX)
    }

    pub fn verify_recording(&self, id: RecordingId) -> Result<Verification, StorageError> {
        let descriptor = self
            .catalog
            .recording(id)?
            .ok_or(StorageError::UnknownRecording(id))?;
        verify_reader(RecordingReader::new(
            &self.directory,
            descriptor,
            self.checksum,
        )?)
    }
}
