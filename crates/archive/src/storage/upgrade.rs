//! Offline conversion of the fixed-entry Aeron 2.x catalog to the modern layout.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use aerolith_codec::{ARCHIVE_SCHEMA_ID, Header, Message, template};

use super::{ArchiveStorage, StorageConfig, StorageError, SyncLevel, VERSION, corrupt, epoch_ms};

const LEGACY_ENTRY: u64 = 1024;

impl ArchiveStorage {
    /// Convert a quiescent, checksum-free Aeron 2.x archive into a new directory.
    /// Leave the legacy directory and its files intact. Supply a destination
    /// that does not exist and coordinate its creation with other archive owners.
    pub fn upgrade_v2(
        source: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<(), StorageError> {
        let (source, destination) = (source.as_ref(), destination.as_ref());
        if source.join("archive-mark.lnk").try_exists()? {
            return Err(StorageError::Unsupported("separate mark-file directories"));
        }
        if fs::symlink_metadata(destination).is_ok() {
            return Err(StorageError::InvalidConfig(
                "upgrade destination already exists",
            ));
        }
        let old_mark = File::open(source.join("archive-mark.dat"))?;
        match old_mark.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StorageError::DirectoryBusy),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let mut mark = [0; 16];
        old_mark.read_exact_at(&mut mark, 0)?;
        let mark_version = i32::from_le_bytes(mark[..4].try_into().expect("legacy mark version"));
        if mark_version >> 16 != 2 {
            return Err(StorageError::Unsupported(
                "expected legacy major-2 mark file",
            ));
        }
        let timestamp = i64::from_le_bytes(mark[8..16].try_into().expect("legacy mark heartbeat"));
        if timestamp > 0 && epoch_ms()?.saturating_sub(timestamp) <= 10_000 {
            return Err(StorageError::DirectoryBusy);
        }

        let parent = destination
            .parent()
            .filter(|part| !part.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut stage = None;
        for attempt in 0..32 {
            let path = parent.join(format!(
                ".aerolith-upgrade-{}-{attempt}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => {
                    stage = Some(Stage(path));
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        let stage = stage.ok_or(StorageError::InvalidConfig(
            "could not reserve an upgrade staging directory",
        ))?;
        convert_catalog(source, &stage.0)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let name = entry.file_name();
            if super::migration::parse_segment(&name).is_some() {
                let path = entry.path();
                if !entry.file_type()?.is_file() {
                    return Err(corrupt(&path, "legacy segment is not a regular file"));
                }
                let output = stage.0.join(name);
                fs::copy(path, &output)?;
                File::open(output)?.sync_all()?;
            }
        }
        let archive = Self::open(
            &stage.0,
            StorageConfig {
                catalog_sync: SyncLevel::DataAndMetadata,
                segment_sync: SyncLevel::DataAndMetadata,
                ..StorageConfig::default()
            },
        )?;
        for descriptor in archive.recordings_from(super::RecordingId(0), usize::MAX) {
            archive.verify_recording(descriptor?.id)?;
        }
        archive.close()?;
        SyncLevel::DataAndMetadata.sync_directory(&stage.0)?;
        if destination.try_exists()? {
            return Err(StorageError::InvalidConfig(
                "upgrade destination already exists",
            ));
        }
        fs::rename(&stage.0, destination)?;
        SyncLevel::DataAndMetadata.sync_directory(parent)?;
        Ok(())
    }
}

struct Stage(PathBuf);

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn convert_catalog(source: &Path, stage: &Path) -> Result<(), StorageError> {
    let path = source.join("archive.catalog");
    let input = File::open(&path)?;
    let size = input.metadata()?.len();
    let mut frame = [0; LEGACY_ENTRY as usize];
    input.read_exact_at(&mut frame, 0)?;
    let version = i32::from_le_bytes(frame[..4].try_into().expect("legacy catalog version"));
    let frame_length = i32::from_le_bytes(frame[4..8].try_into().expect("legacy slot size"));
    if version >> 16 != 2 || frame_length as u64 != LEGACY_ENTRY || frame[16..20] != [0; 4] {
        return Err(StorageError::Unsupported(
            "expected the fixed-entry major-2 catalog",
        ));
    }
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(stage.join("archive.catalog"))?;
    let mut header = [0; 32];
    header[..4].copy_from_slice(&VERSION.to_le_bytes());
    header[4..8].copy_from_slice(&32i32.to_le_bytes());
    header[16..20].copy_from_slice(&64i32.to_le_bytes());
    let layout = template(ARCHIVE_SCHEMA_ID, 22).expect("recording descriptor layout");
    let mut last = -1i64;
    let mut target = 32;
    for offset in (LEGACY_ENTRY..size).step_by(LEGACY_ENTRY as usize) {
        // Java's default legacy allocation can end with a partial unused slot.
        let available = (size - offset).min(LEGACY_ENTRY) as usize;
        if available < 4 {
            break;
        }
        input.read_exact_at(&mut frame[..available], offset)?;
        let declared = i32::from_le_bytes(frame[..4].try_into().expect("legacy descriptor size"));
        if declared == 0 {
            break;
        }
        let length = usize::try_from(declared)
            .map_err(|_| corrupt(&path, "negative legacy descriptor length"))?;
        if length < 80
            || length + 32 > available
            || frame[8..12] != [0; 4]
            || !matches!(frame[4], 0 | 1)
        {
            return Err(corrupt(&path, "invalid legacy descriptor framing"));
        }
        let (_, used) = Message::decode_body(
            Header {
                block_length: layout.block_length,
                template_id: 22,
                schema_id: ARCHIVE_SCHEMA_ID,
                version: layout.schema_version,
            },
            &frame[32..32 + length],
        )
        .map_err(|_| corrupt(&path, "invalid legacy descriptor"))?;
        let id = i64::from_le_bytes(frame[48..56].try_into().expect("recording ID"));
        if id <= last {
            return Err(corrupt(
                &path,
                "legacy recording IDs are not strictly increasing",
            ));
        }
        last = id;
        let aligned = (32 + used).next_multiple_of(64);
        frame[32 + used..aligned].fill(0);
        frame[..4].copy_from_slice(&((aligned - 32) as i32).to_le_bytes());
        frame[5..8].fill(0);
        output.write_all_at(&frame[..aligned], target)?;
        target += aligned as u64;
    }
    let next = last.checked_add(1).ok_or(StorageError::CatalogFull)?;
    header[8..16].copy_from_slice(&next.to_le_bytes());
    output.write_all_at(&header, 0)?;
    output.sync_all()?;
    Ok(())
}
