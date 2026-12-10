//! Atomic replacement of a modern Aeron catalog for infrequent, larger edits.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::StorageError;

pub(super) const STAGED_CATALOG: &str = ".aerolith-catalog-stage";

pub(super) fn discard_stage(directory: &Path) -> Result<(), StorageError> {
    match fs::remove_file(directory.join(STAGED_CATALOG)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Remove an unpublished temporary file on ordinary errors. Startup handles
/// files left by interrupted processes after acquiring directory ownership.
pub(super) struct StagedCatalog(pub PathBuf);

impl Drop for StagedCatalog {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
