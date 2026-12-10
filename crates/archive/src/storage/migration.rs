//! Recoverable segment moves with hard links and one atomic catalog publication.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::{
    ArchiveStorage, Catalog, RecordingId, RecordingSpec, StorageError, SyncLevel, corrupt, segment,
};
use aerolith_codec::frame::segment_base_position;

const STAGING_DIRECTORY: &str = ".aerolith-segment-stage";
const PURGE_DIRECTORY: &str = ".aerolith-purge-stage";

impl ArchiveStorage {
    /// Move the complete visible extent of a stopped recording into an adjacent recording.
    /// Leaves the source recording ID present with an empty range.
    pub fn migrate_segments(
        &mut self,
        source: RecordingId,
        destination: RecordingId,
    ) -> Result<u64, StorageError> {
        self.check_health()?;
        let src = self
            .catalog
            .recording(source)?
            .ok_or(StorageError::UnknownRecording(source))?;
        let dst = self
            .catalog
            .recording(destination)?
            .ok_or(StorageError::UnknownRecording(destination))?;
        let src_stop = src
            .stop_position
            .ok_or(StorageError::RecordingActive(source))?;
        let (a, b) = (&src.stream, &dst.stream);
        if source == destination
            || a.stream_id != b.stream_id
            || a.term_length != b.term_length
            || a.segment_length != b.segment_length
            || a.initial_term_id != b.initial_term_id
            || a.mtu_length != b.mtu_length
        {
            return Err(StorageError::InvalidRecording(
                "migration recording geometries do not match",
            ));
        }
        if a.start_position == src_stop {
            return Ok(0);
        }
        let (join, destination_field, destination_position) = if src_stop == b.start_position {
            (src_stop, 5, a.start_position)
        } else if dst.stop_position == Some(a.start_position) {
            (a.start_position, 6, src_stop)
        } else {
            return Err(StorageError::InvalidPosition(
                "migration ranges are not contiguous",
            ));
        };
        if base_for(a, join)? != join || base_for(b, join)? != join {
            return Err(StorageError::InvalidPosition(
                "migration join must be a segment boundary in both recordings",
            ));
        }

        let first = base_for(a, a.start_position)?;
        let mut segments = Vec::new();
        for base in (first..src_stop).step_by(a.segment_length as usize) {
            let source = segment::segment_path(&self.directory, source, base);
            let destination = segment::segment_path(&self.directory, destination, base);
            let info = fs::symlink_metadata(&source)?;
            if !info.is_file() || info.len() != u64::from(a.segment_length) {
                return Err(corrupt(
                    &source,
                    "migration source segment length or file type",
                ));
            }
            require_absent(&destination)?;
            segments.push((source, destination));
        }
        let trailing = (base_for(a, src_stop)? == src_stop)
            .then(|| segment::segment_path(&self.directory, source, src_stop))
            .filter(|path| path.is_file());
        self.verify_recording(source)?;

        let stage = self.directory.join(STAGING_DIRECTORY);
        let sync = self.config.catalog_sync;
        let outcome = (|| {
            fs::create_dir(&stage)?;
            sync.sync_directory(&self.directory)?;
            for (source, destination) in &segments {
                let source_link = stage.join(source.file_name().expect("segment filename"));
                let destination_link =
                    stage.join(destination.file_name().expect("segment filename"));
                fs::hard_link(source, source_link)?;
                fs::hard_link(source, &destination_link)?;
                // Publish the recovery link before the canonical destination.
                sync.sync_directory(&stage)?;
                fs::hard_link(destination_link, destination)?;
            }
            if let Some(path) = trailing {
                fs::hard_link(
                    &path,
                    stage.join(path.file_name().expect("segment filename")),
                )?;
            }
            sync.sync_directory(&stage)?;
            sync.sync_directory(&self.directory)?;
            self.catalog.migrate_ranges(
                source,
                a.start_position,
                destination,
                destination_field,
                destination_position,
            )?;
            finish(&self.directory, &self.catalog, sync)?;
            Ok(segments.len() as u64)
        })();
        outcome.or_else(|error| self.write_failure(error))
    }
}

/// Stage canonical files selected by a single-range deletion before committing
/// its catalog change. Legacy .del files are already outside the replay path.
pub(super) fn stage_removals(
    directory: &Path,
    files: &[(i64, std::path::PathBuf)],
    sync: SyncLevel,
    whole_recording: bool,
) -> Result<(), StorageError> {
    let stage = directory.join(if whole_recording {
        PURGE_DIRECTORY
    } else {
        STAGING_DIRECTORY
    });
    fs::create_dir(&stage)?;
    for (_, path) in files {
        let name = path.file_name().expect("segment name");
        if parse_segment(name).is_some() {
            fs::hard_link(path, stage.join(name))?;
        }
    }
    sync.sync_directory(&stage)?;
    sync.sync_directory(directory)?;
    Ok(())
}

/// Resolve staged links against the currently published catalog. Called only
/// with directory ownership. The catalog's two ranges change atomically.
pub(super) fn finish(
    directory: &Path,
    catalog: &Catalog,
    sync: SyncLevel,
) -> Result<(), StorageError> {
    finish_stage(directory, catalog, sync, false)?;
    finish_stage(directory, catalog, sync, true)
}

fn finish_stage(
    directory: &Path,
    catalog: &Catalog,
    sync: SyncLevel,
    whole_recording: bool,
) -> Result<(), StorageError> {
    let stage = directory.join(if whole_recording {
        PURGE_DIRECTORY
    } else {
        STAGING_DIRECTORY
    });
    match fs::symlink_metadata(&stage) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
        Ok(info) if !info.is_dir() => {
            return Err(corrupt(&stage, "segment staging path is not a directory"));
        }
        Ok(_) => {}
    }
    let mut bounds = std::collections::BTreeMap::new();
    for entry in fs::read_dir(&stage)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let (id, base) =
            parse_segment(&name).ok_or_else(|| corrupt(&path, "invalid staged segment name"))?;
        let staged = fs::symlink_metadata(&path)?;
        if !staged.is_file() {
            return Err(corrupt(&path, "invalid staged segment"));
        }
        let (first, stop) = match bounds.entry(id) {
            std::collections::btree_map::Entry::Occupied(bounds) => *bounds.get(),
            std::collections::btree_map::Entry::Vacant(bounds) => {
                if catalog.is_deleted(id) {
                    *bounds.insert((0, 0))
                } else if whole_recording && catalog.contains(id) {
                    // A detached prefix is still part of an uncommitted whole-recording purge.
                    *bounds.insert((0, i64::MAX))
                } else {
                    let descriptor = catalog
                        .recording(id)?
                        .ok_or_else(|| corrupt(&path, "unknown staged recording"))?;
                    let first = base_for(&descriptor.stream, descriptor.stream.start_position)?;
                    let mut stop = descriptor.stop_position.unwrap_or(i64::MAX);
                    if stop == descriptor.stream.start_position {
                        stop = first;
                    }
                    *bounds.insert((first, stop))
                }
            }
        };
        let canonical = directory.join(&name);
        let visible = (first..stop).contains(&base);
        match fs::symlink_metadata(&canonical) {
            Ok(info)
                if info.is_file() && info.dev() == staged.dev() && info.ino() == staged.ino() =>
            {
                if !visible {
                    fs::remove_file(&canonical)?;
                }
            }
            Ok(_) => {
                return Err(corrupt(
                    &canonical,
                    "staged segment conflicts with canonical file",
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if visible {
                    fs::hard_link(&path, &canonical)?;
                }
            }
            Err(error) => return Err(error.into()),
        }
        sync.sync_directory(directory)?;
        fs::remove_file(path)?;
    }
    sync.sync_directory(&stage)?;
    fs::remove_dir(stage)?;
    sync.sync_directory(directory)?;
    Ok(())
}

pub(super) fn parse_segment(name: &std::ffi::OsStr) -> Option<(RecordingId, i64)> {
    let (id, base) = name.to_str()?.strip_suffix(".rec")?.split_once('-')?;
    let (id, base): (i64, i64) = (id.parse().ok()?, base.parse().ok()?);
    (id >= 0 && base >= 0).then_some((RecordingId(id), base))
}

fn require_absent(path: &Path) -> Result<(), StorageError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(_) => Err(StorageError::InvalidRecording(
            "migration destination segment already exists",
        )),
    }
}

fn base_for(stream: &RecordingSpec, position: i64) -> Result<i64, StorageError> {
    Ok(segment_base_position(
        stream.start_position,
        position,
        stream.term_length,
        stream.segment_length,
    )?)
}
