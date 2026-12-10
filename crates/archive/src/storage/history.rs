//! Owner-serialized history edits in the upstream catalog and segment formats.

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use aerolith_codec::frame::{DATA_HEADER_LENGTH, FrameHeader, segment_base_position};

use super::{
    ArchiveStorage, Checksum, FRAME_ALIGNMENT, RecordingDescriptor, RecordingId, RecordingSpec,
    SegmentCursor, StorageError, SyncLevel, corrupt, segment,
};

impl ArchiveStorage {
    /// Verify every frame in the visible range of a stopped recording.
    /// Data payloads can only be structurally verified in checksum-free archives.
    pub fn verify_recording(&self, id: RecordingId) -> Result<Verification, StorageError> {
        verify_reader(self.reader(id)?)
    }

    /// Continue a stopped recording at its exact stop with a new image.
    /// Preserve its recording ID, original range start, channels, and geometry.
    pub fn extend_recording(
        &mut self,
        id: RecordingId,
        image: &RecordingSpec,
    ) -> Result<(), StorageError> {
        let descriptor = self.history_descriptor(id)?;
        let stop = descriptor
            .stop_position
            .ok_or(StorageError::RecordingActive(id))?;
        let mut stream = descriptor.stream;
        if image.start_position != stop
            || image.stream_id != stream.stream_id
            || image.initial_term_id != stream.initial_term_id
            || image.term_length != stream.term_length
            || image.mtu_length != stream.mtu_length
        {
            return Err(StorageError::InvalidExtension);
        }
        let base = base_for(&stream, stop)?;
        let files = files_for(&self.directory, id, |file_base| {
            file_base > base || (file_base == base && stop == base)
        })?;
        let tail = (stop > base).then(|| segment::segment_path(&self.directory, id, base));
        let outcome = (|| {
            if let Some(path) = tail
                && (open_segment(&path, false)?.is_some() || stop > stream.start_position)
            {
                erase_tail(
                    &path,
                    (stop - base) as u64,
                    stream.segment_length,
                    self.config.segment_sync,
                )?;
            }
            delete_files(&self.directory, files, self.config.segment_sync)?;
            stream.session_id = image.session_id;
            let writer = segment::ActiveRecording::resume(
                &self.directory,
                id,
                stream,
                stop,
                self.config.segment_sync,
            )?;
            self.catalog.extend(id, image.session_id)?;
            self.active.insert(id, writer);
            Ok(())
        })();
        outcome.or_else(|error| self.write_failure(error))
    }

    /// Replace the channel fields with an atomic catalog publication.
    pub fn update_recording_channel(
        &mut self,
        id: RecordingId,
        stripped: &str,
        original: &str,
    ) -> Result<(), StorageError> {
        self.check_health()?;
        self.catalog
            .update_channels(id, stripped, original)
            .or_else(|error| self.write_failure(error))
    }

    /// Shorten a stopped recording. The new stop must be an existing frame boundary.
    /// Publish the shorter range before erasing bytes or removing segment files.
    pub fn truncate_recording(
        &mut self,
        id: RecordingId,
        position: i64,
    ) -> Result<u64, StorageError> {
        self.truncate(id, position, false)
    }

    /// Verify all retained frames and remove a damaged suffix at an operator-chosen position.
    /// This requires a stopped descriptor and allows a corrupt frame at the cut itself.
    pub fn repair_recording_tail(
        &mut self,
        id: RecordingId,
        position: i64,
    ) -> Result<u64, StorageError> {
        self.truncate(id, position, true)
    }

    fn truncate(
        &mut self,
        id: RecordingId,
        position: i64,
        repair: bool,
    ) -> Result<u64, StorageError> {
        let descriptor = self.history_descriptor(id)?;
        let stop = descriptor
            .stop_position
            .ok_or(StorageError::RecordingActive(id))?;
        let stream = &descriptor.stream;
        let start = stream.start_position;
        if position < start || position > stop || position % FRAME_ALIGNMENT != 0 {
            return Err(StorageError::InvalidPosition(
                "truncate position is outside the recording or misaligned",
            ));
        }
        let base = base_for(stream, position)?;
        if repair {
            let mut cursor = SegmentCursor::new(descriptor.clone());
            let mut buffer = vec![0; stream.mtu_length as usize];
            let mut current = start;
            while current < position {
                let frame = self.read_replay_frame(&mut cursor, current, position, &mut buffer)?;
                current += frame.header.aligned_length()? as i64;
            }
        } else if position != start && position != stop {
            let mut cursor = SegmentCursor::new(descriptor.clone());
            let mut buffer = vec![0; stream.mtu_length as usize];
            self.read_replay_frame(&mut cursor, position, stop, &mut buffer)
                .map_err(|error| match error {
                    StorageError::InvalidFrame(_) | StorageError::InvalidRecording(_) => {
                        StorageError::InvalidBoundary
                    }
                    other => other,
                })?;
        }
        let keep_tail = position > start && position > base;
        let files = files_for(&self.directory, id, |file_base| {
            position == start || file_base > base || (!keep_tail && file_base == base)
        })?;
        let tail = keep_tail.then(|| segment::segment_path(&self.directory, id, base));
        if let Some(path) = &tail {
            let file = open_segment(path, false)?
                .ok_or_else(|| corrupt(path, "truncated segment is absent"))?;
            if file.metadata()?.len() < (position - base) as u64 {
                return Err(corrupt(path, "truncated segment ends before its new stop"));
            }
        }
        let count = if position == start {
            files.len() as u64
        } else {
            // Upstream reports candidate segment names, including a possibly
            // absent empty segment at the old stop boundary.
            let candidates =
                (stop - base) / i64::from(stream.segment_length) + i64::from(position == base);
            (candidates as u64).max(files.len() as u64)
        };
        let outcome = (|| {
            if position != stop {
                self.catalog.set_stop(id, position)?;
            }
            if let Some(path) = tail {
                erase_tail(
                    &path,
                    (position - base) as u64,
                    stream.segment_length,
                    self.config.segment_sync,
                )?;
            }
            delete_files(&self.directory, files, self.config.segment_sync)?;
            Ok(count)
        })();
        outcome.or_else(|error| self.write_failure(error))
    }

    /// Detach an initial range of segments by advancing the catalog start.
    /// The data files retain their original names for a later attach.
    pub fn detach_segments(&mut self, id: RecordingId, start: i64) -> Result<(), StorageError> {
        let descriptor = self.history_descriptor(id)?;
        self.validate_detach(&descriptor, start)?;
        self.catalog
            .set_start(id, start)
            .or_else(|error| self.write_failure(error))
    }

    /// Remove detached files while preserving the catalog's visible recording range.
    pub fn delete_detached_segments(&mut self, id: RecordingId) -> Result<u64, StorageError> {
        let descriptor = self.history_descriptor(id)?;
        let stream = &descriptor.stream;
        let base = base_for(stream, stream.start_position)?;
        let segment_length = i64::from(stream.segment_length);
        let files = files_for(&self.directory, id, |file_base| {
            file_base < base && (base - file_base) % segment_length == 0
        })?;
        let count = files
            .first()
            .map_or(0, |(first, _)| ((base - first) / segment_length) as u64);
        delete_files(&self.directory, files, self.config.segment_sync)
            .or_else(|error| self.write_failure(error))?;
        Ok(count)
    }

    /// Advance the start and delete the newly detached segments.
    pub fn purge_segments(&mut self, id: RecordingId, start: i64) -> Result<u64, StorageError> {
        let descriptor = self.history_descriptor(id)?;
        let old_base = self.validate_detach(&descriptor, start)?;
        let segment_length = i64::from(descriptor.stream.segment_length);
        let files = files_for(&self.directory, id, |base| {
            (old_base..start).contains(&base) && (base - old_base) % segment_length == 0
        })?;
        let count = ((start - old_base) / segment_length) as u64;
        let outcome = (|| {
            let sync = self.config.catalog_sync;
            super::migration::stage_removals(&self.directory, &files, sync, false)?;
            self.catalog.set_start(id, start)?;
            super::migration::finish(&self.directory, &self.catalog, sync)?;
            delete_files(&self.directory, files, self.config.segment_sync)?;
            Ok(count)
        })();
        outcome.or_else(|error| self.write_failure(error))
    }

    /// Restore consecutive detached files directly preceding the recording.
    /// Inspect all candidate files before moving the catalog start.
    pub fn attach_segments(&mut self, id: RecordingId) -> Result<u64, StorageError> {
        let descriptor = self.history_descriptor(id)?;
        let stream = &descriptor.stream;
        let mut start = stream.start_position;
        let length = i64::from(stream.segment_length);
        let mut count = 0;
        while start >= length && start == base_for(stream, start)? {
            let base = start - length;
            let path = segment::segment_path(&self.directory, id, base);
            let Some(file) = open_segment(&path, false)? else {
                break;
            };
            let joined = attachment_start(&file, &path, base, stream)?;
            verify_attachment(&file, &path, base, joined, stream, self.config.checksum)?;
            count += 1;
            start = joined;
            if start != base {
                break;
            }
        }
        if count > 0 {
            self.catalog
                .set_start(id, start)
                .or_else(|error| self.write_failure(error))?;
        }
        Ok(count)
    }

    /// Invalidate a stopped recording and remove its files. A previously
    /// committed tombstone can be retried to finish physical cleanup.
    pub fn purge_recording(&mut self, id: RecordingId) -> Result<u64, StorageError> {
        self.check_health()?;
        let deleted = self.catalog.is_deleted(id);
        if !deleted && self.history_descriptor(id)?.stop_position.is_none() {
            return Err(StorageError::RecordingActive(id));
        }
        let files = files_for(&self.directory, id, |_| true)?;
        let count = files.len() as u64;
        let outcome = (|| {
            if !deleted {
                let sync = self.config.catalog_sync;
                super::migration::stage_removals(&self.directory, &files, sync, true)?;
                self.catalog.tombstone(id)?;
                super::migration::finish(&self.directory, &self.catalog, sync)?;
            }
            delete_files(&self.directory, files, self.config.segment_sync)?;
            Ok(count)
        })();
        outcome.or_else(|error| self.write_failure(error))
    }

    fn history_descriptor(&self, id: RecordingId) -> Result<RecordingDescriptor, StorageError> {
        self.check_health()?;
        self.catalog
            .recording(id)?
            .ok_or(StorageError::UnknownRecording(id))
    }

    fn validate_detach(
        &self,
        descriptor: &RecordingDescriptor,
        position: i64,
    ) -> Result<i64, StorageError> {
        let stream = &descriptor.stream;
        let end = descriptor
            .stop_position
            .or_else(|| self.recording_position(descriptor.id))
            .ok_or(StorageError::RecordingActive(descriptor.id))?;
        let first = base_for(stream, stream.start_position)?;
        let last = base_for(stream, end)?;
        if position < stream.start_position
            || position > last
            || (position - first) % i64::from(stream.segment_length) != 0
            || position == first
        {
            return Err(StorageError::InvalidPosition(
                "detach requires a later segment boundary within the recorded range",
            ));
        }
        Ok(first)
    }
}

/// Structural verification of a stopped recording's visible range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verification {
    pub stop_position: i64,
    pub frames: u64,
}

pub(super) fn verify_reader(
    mut reader: super::RecordingReader<'_>,
) -> Result<Verification, StorageError> {
    let mut result = Verification {
        stop_position: reader.position(),
        frames: 0,
    };
    // An Aeron MTU fits in an unsigned 16-bit length.
    let mut buffer = vec![0; 65_536];
    while reader.next(&mut buffer)?.is_some() {
        result.frames += 1;
        result.stop_position = reader.position();
    }
    Ok(result)
}

fn base_for(stream: &RecordingSpec, position: i64) -> Result<i64, StorageError> {
    Ok(segment_base_position(
        stream.start_position,
        position,
        stream.term_length,
        stream.segment_length,
    )?)
}

fn open_segment(path: &Path, writable: bool) -> Result<Option<File>, StorageError> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(Some(
            OpenOptions::new().read(true).write(writable).open(path)?,
        )),
        Ok(_) => Err(corrupt(path, "segment path is not a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn erase_tail(path: &Path, offset: u64, length: u32, sync: SyncLevel) -> Result<(), StorageError> {
    let file =
        open_segment(path, true)?.ok_or_else(|| corrupt(path, "truncated segment is absent"))?;
    if file.metadata()?.len() < offset {
        return Err(corrupt(path, "truncated segment ends before its new stop"));
    }
    file.set_len(offset)?;
    file.set_len(u64::from(length))?;
    sync.sync(&file)?;
    Ok(())
}

fn files_for(
    directory: &Path,
    id: RecordingId,
    include: impl Fn(i64) -> bool,
) -> Result<Vec<(i64, PathBuf)>, StorageError> {
    let prefix = format!("{}-", id.0);
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().and_then(|name| name.strip_prefix(&prefix)) else {
            continue;
        };
        let Some(number) = name
            .strip_suffix(".rec")
            .or_else(|| name.strip_suffix(".rec.del"))
        else {
            continue;
        };
        let Ok(base) = number.parse::<i64>() else {
            continue;
        };
        if base >= 0 && include(base) {
            let path = entry.path();
            if !entry.file_type()?.is_file() {
                return Err(corrupt(&path, "segment path is not a regular file"));
            }
            files.push((base, path));
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn delete_files(
    directory: &Path,
    files: Vec<(i64, PathBuf)>,
    sync: SyncLevel,
) -> Result<(), StorageError> {
    for (_, path) in files {
        match fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    sync.sync_directory(directory)?;
    Ok(())
}

fn attachment_start(
    file: &File,
    path: &Path,
    base: i64,
    stream: &RecordingSpec,
) -> Result<i64, StorageError> {
    if file.metadata()?.len() != u64::from(stream.segment_length) {
        return Err(corrupt(path, "detached segment has incorrect length"));
    }
    let mut window = [0; 4096];
    for offset in (0..stream.term_length).step_by(window.len()) {
        file.read_exact_at(&mut window, u64::from(offset))?;
        for (index, header) in window.chunks_exact(DATA_HEADER_LENGTH).enumerate() {
            let length = i32::from_le_bytes(header[..4].try_into().expect("frame length"));
            if length > 0 {
                return Ok(base + i64::from(offset) + (index * DATA_HEADER_LENGTH) as i64);
            }
            if header.iter().any(|&byte| byte != 0) {
                return Err(corrupt(
                    path,
                    "nonzero bytes before the first detached frame",
                ));
            }
        }
    }
    Err(corrupt(
        path,
        "missing frame in first term of detached segment",
    ))
}

fn verify_attachment(
    file: &File,
    path: &Path,
    base: i64,
    start: i64,
    stream: &RecordingSpec,
    checksum: Option<Checksum>,
) -> Result<(), StorageError> {
    let end = base + i64::from(stream.segment_length);
    let mut bytes = [0; DATA_HEADER_LENGTH];
    let mut position = start;
    let mut payload = checksum.map(|_| vec![0; stream.mtu_length as usize]);
    while position < end {
        file.read_exact_at(&mut bytes, (position - base) as u64)?;
        let frame = FrameHeader::read(&bytes)
            .map_err(|_| corrupt(path, "invalid header in detached segment"))?;
        segment::validate_header(stream, frame, position, false)
            .map_err(|_| corrupt(path, "invalid frame geometry in detached segment"))?;
        if let (Some(checksum), Some(payload)) = (checksum, &mut payload)
            && frame.kind == aerolith_codec::frame::FrameKind::Data
        {
            segment::check_payload(
                file,
                path,
                (position - base) as u64,
                frame,
                checksum,
                payload,
            )?;
        }
        position += frame.aligned_length()? as i64;
    }
    if position != end {
        return Err(corrupt(path, "detached frames exceed segment end"));
    }
    Ok(())
}
