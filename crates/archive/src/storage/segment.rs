//! Archive segment positions and positional frame I/O.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use aerolith_codec::frame::{
    DATA_HEADER_LENGTH, FRAME_ALIGNMENT, FrameError, FrameHeader, FrameKind, segment_base_position,
    split_frame,
};

use super::{
    Checksum, RecordingDescriptor, RecordingId, RecordingSpec, StorageConfig, StorageError,
    SyncLevel, corrupt,
};

const RECOVERY_PAGE: u64 = 4096;

/// A checked stored frame borrowed from the caller's buffer.
#[derive(Debug)]
pub struct StoredFrame<'a> {
    pub position: i64,
    pub header: FrameHeader,
    /// Aligned data bytes, or the 32-byte padding header.
    pub bytes: &'a [u8],
}

/// A synchronous frame cursor bounded by a stopped descriptor's position.
pub struct RecordingReader<'a> {
    directory: &'a Path,
    cursor: SegmentCursor,
    position: i64,
    stop: i64,
    checksum: Option<Checksum>,
}

impl<'a> RecordingReader<'a> {
    pub(super) fn new(
        directory: &'a Path,
        recording: RecordingDescriptor,
        checksum: Option<Checksum>,
    ) -> Result<Self, StorageError> {
        let stop = recording
            .stop_position
            .ok_or(StorageError::RecordingActive(recording.id))?;
        Ok(Self {
            directory,
            position: recording.stream.start_position,
            stop,
            checksum,
            cursor: SegmentCursor::new(recording),
        })
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    /// Reads the next stored frame. The cursor stays at the same position on error.
    pub fn next<'b>(
        &mut self,
        output: &'b mut [u8],
    ) -> Result<Option<StoredFrame<'b>>, StorageError> {
        if self.position == self.stop {
            return Ok(None);
        }
        let frame = self.cursor.read_at(
            self.directory,
            self.position,
            self.stop,
            output,
            self.checksum,
        )?;
        self.position = advance(self.position, frame.header.aligned_length()?)?;
        Ok(Some(frame))
    }
}

/// Reads complete, unfragmented event payloads from a stopped recording.
pub struct EventReader<'a> {
    reader: RecordingReader<'a>,
    buffer: Vec<u8>,
}

impl<'a> EventReader<'a> {
    pub(super) fn new(reader: RecordingReader<'a>) -> Self {
        let buffer = vec![0; reader.cursor.recording.stream.mtu_length as usize];
        Self { reader, buffer }
    }

    /// The position of the next stored frame, including any intervening padding.
    pub fn position(&self) -> i64 {
        self.reader.position()
    }

    /// Returns the next payload without its header or alignment bytes. Padding
    /// frames are skipped. A fragmented message returns an error at that frame.
    pub fn next_event(&mut self) -> Result<Option<&[u8]>, StorageError> {
        loop {
            let Some(frame) = self.reader.next(&mut self.buffer)? else {
                return Ok(None);
            };
            if frame.header.kind == FrameKind::Padding {
                continue;
            }
            if frame.header.flags & 0xc0 != 0xc0 {
                self.reader.position = frame.position;
                return Err(StorageError::Unsupported("fragmented event payload"));
            }
            let length = frame.header.frame_length;
            return Ok(Some(&self.buffer[DATA_HEADER_LENGTH..length]));
        }
    }
}

pub(crate) struct SegmentCursor {
    recording: RecordingDescriptor,
    segment: Option<(i64, File)>,
}

impl SegmentCursor {
    pub(crate) fn new(recording: RecordingDescriptor) -> Self {
        Self {
            recording,
            segment: None,
        }
    }

    pub(super) fn read_at<'a>(
        &mut self,
        directory: &Path,
        position: i64,
        recorded_position: i64,
        output: &'a mut [u8],
        checksum: Option<Checksum>,
    ) -> Result<StoredFrame<'a>, StorageError> {
        let stream = &self.recording.stream;
        if position >= recorded_position {
            return Err(FrameError::InvalidPosition.into());
        }
        let base = segment_base_position(
            stream.start_position,
            position,
            stream.term_length,
            stream.segment_length,
        )?;
        if self
            .segment
            .as_ref()
            .is_none_or(|(current, _)| *current != base)
        {
            let file = File::open(segment_path(directory, self.recording.id, base))?;
            self.segment = Some((base, file));
        }
        let (_, file) = self.segment.as_ref().expect("segment is open");
        let offset = (position - base) as u64;
        let mut header_bytes = [0; DATA_HEADER_LENGTH];
        file.read_exact_at(&mut header_bytes, offset)?;
        let header = FrameHeader::read(&header_bytes)?;
        validate_header(stream, header, position, false)?;
        let aligned = header.aligned_length()?;
        let next = advance(position, aligned)?;
        if next > recorded_position || offset + aligned as u64 > u64::from(stream.segment_length) {
            return Err(FrameError::InvalidLength.into());
        }
        let physical = if header.kind == FrameKind::Padding {
            DATA_HEADER_LENGTH
        } else {
            aligned
        };
        let bytes = output
            .get_mut(..physical)
            .ok_or(StorageError::BufferTooSmall { required: physical })?;
        bytes[..DATA_HEADER_LENGTH].copy_from_slice(&header_bytes);
        if physical > DATA_HEADER_LENGTH {
            file.read_exact_at(
                &mut bytes[DATA_HEADER_LENGTH..],
                offset + DATA_HEADER_LENGTH as u64,
            )?;
        }
        if let Some(checksum) = checksum
            && header.kind == FrameKind::Data
            && checksum.digest(&bytes[DATA_HEADER_LENGTH..]) != header.session_id as u32
        {
            return Err(corrupt(
                &segment_path(directory, self.recording.id, base),
                "recording frame checksum mismatch",
            ));
        }
        Ok(StoredFrame {
            position,
            header,
            bytes,
        })
    }
}

pub(super) struct ActiveRecording {
    stream: RecordingSpec,
    position: i64,
    base: i64,
    file: File,
}

impl ActiveRecording {
    pub(super) fn start(
        directory: &Path,
        id: RecordingId,
        stream: RecordingSpec,
        sync: SyncLevel,
    ) -> Result<Self, StorageError> {
        let position = stream.start_position;
        let base = segment_base_position(
            position,
            position,
            stream.term_length,
            stream.segment_length,
        )?;
        let file = open_new(directory, id, base, stream.segment_length, sync)?;
        Ok(Self {
            stream,
            position,
            base,
            file,
        })
    }

    pub(super) fn resume(
        directory: &Path,
        id: RecordingId,
        stream: RecordingSpec,
        position: i64,
        sync: SyncLevel,
    ) -> Result<Self, StorageError> {
        let base = segment_base_position(
            stream.start_position,
            position,
            stream.term_length,
            stream.segment_length,
        )?;
        let file = if position == base {
            open_new(directory, id, base, stream.segment_length, sync)?
        } else {
            let path = segment_path(directory, id, base);
            if position == stream.start_position && !path.try_exists()? {
                open_new(directory, id, base, stream.segment_length, sync)?
            } else {
                OpenOptions::new().read(true).write(true).open(path)?
            }
        };
        Ok(Self {
            stream,
            position,
            base,
            file,
        })
    }

    pub(super) fn position(&self) -> i64 {
        self.position
    }

    pub(super) fn append_event(
        &mut self,
        directory: &Path,
        id: RecordingId,
        payload: &[u8],
        scratch: &mut Vec<u8>,
        sync: SyncLevel,
        checksum: Option<Checksum>,
    ) -> Result<i64, StorageError> {
        if payload.len() > self.stream.mtu_length as usize - DATA_HEADER_LENGTH {
            return Err(StorageError::InvalidRecording(
                "event payload exceeds recording MTU",
            ));
        }
        let length = DATA_HEADER_LENGTH + payload.len();
        let aligned = length.next_multiple_of(FRAME_ALIGNMENT);
        let term_length = i64::from(self.stream.term_length);
        let remaining = (term_length - self.position % term_length) as usize;
        let padding = if aligned > remaining { remaining } else { 0 };
        if advance(self.position, padding + aligned)? > self.stream.position_limit() {
            return Err(FrameError::InvalidPosition.into());
        }
        if padding != 0 {
            let mut header = [0; DATA_HEADER_LENGTH];
            self.encode_event_header(&mut header, padding, FrameKind::Padding);
            self.append(directory, id, &header, sync, checksum)?;
        }
        scratch.resize(aligned, 0);
        scratch[length..].fill(0);
        self.encode_event_header(scratch, length, FrameKind::Data);
        scratch[DATA_HEADER_LENGTH..length].copy_from_slice(payload);
        self.append(directory, id, scratch, sync, checksum)
    }

    fn encode_event_header(&self, frame: &mut [u8], length: usize, kind: FrameKind) {
        let term_length = i64::from(self.stream.term_length);
        let term_offset = (self.position % term_length) as i32;
        let term_id = self
            .stream
            .initial_term_id
            .wrapping_add((self.position / term_length) as i32);
        let frame_type = match kind {
            FrameKind::Data => 1u16,
            FrameKind::Padding => 0u16,
        };
        frame[..DATA_HEADER_LENGTH].fill(0);
        frame[..4].copy_from_slice(&(length as i32).to_le_bytes());
        frame[5] = 0xc0;
        frame[6..8].copy_from_slice(&frame_type.to_le_bytes());
        frame[8..12].copy_from_slice(&term_offset.to_le_bytes());
        frame[12..16].copy_from_slice(&self.stream.session_id.to_le_bytes());
        frame[16..20].copy_from_slice(&self.stream.stream_id.to_le_bytes());
        frame[20..24].copy_from_slice(&term_id.to_le_bytes());
    }

    pub(super) fn append(
        &mut self,
        directory: &Path,
        id: RecordingId,
        bytes: &[u8],
        sync: SyncLevel,
        checksum: Option<Checksum>,
    ) -> Result<i64, StorageError> {
        let first = FrameHeader::read(bytes)?;
        let length = if first.kind == FrameKind::Padding {
            validate_header(&self.stream, first, self.position, true)?;
            let logical = first.aligned_length()?;
            if bytes.len() != DATA_HEADER_LENGTH && bytes.len() != logical {
                return Err(FrameError::InvalidLength.into());
            }
            logical
        } else {
            let mut remaining = bytes;
            let mut position = self.position;
            while !remaining.is_empty() {
                let (header, frame, tail) = split_frame(remaining)?;
                if header.kind != FrameKind::Data {
                    return Err(FrameError::InvalidType.into());
                }
                validate_header(&self.stream, header, position, true)?;
                position = advance(position, frame.len())?;
                remaining = tail;
            }
            bytes.len()
        };

        let term_offset = self.position & (i64::from(self.stream.term_length) - 1);
        if length as u64 > (i64::from(self.stream.term_length) - term_offset) as u64 {
            return Err(FrameError::InvalidLength.into());
        }
        let next = advance(self.position, length)?;
        let segment_end = self
            .base
            .checked_add(i64::from(self.stream.segment_length))
            .ok_or(FrameError::Overflow)?;
        if next > segment_end || next > self.stream.position_limit() {
            return Err(FrameError::InvalidLength.into());
        }
        let offset = (self.position - self.base) as u64;
        let physical = if first.kind == FrameKind::Padding {
            &bytes[..DATA_HEADER_LENGTH]
        } else {
            bytes
        };
        if let Some(checksum) = checksum.filter(|_| first.kind == FrameKind::Data) {
            let mut checked = physical.to_vec();
            let mut start = 0;
            while start < checked.len() {
                let length = FrameHeader::read(&checked[start..])?.aligned_length()?;
                let crc = checksum.digest(&checked[start + DATA_HEADER_LENGTH..start + length]);
                checked[start + 12..start + 16].copy_from_slice(&crc.to_le_bytes());
                start += length;
            }
            self.file.write_all_at(&checked, offset)?;
        } else {
            self.file.write_all_at(physical, offset)?;
        }
        sync.sync(&self.file)?;

        if next == segment_end {
            let file = open_new(directory, id, next, self.stream.segment_length, sync)?;
            self.file = file;
            self.base = next;
        }
        self.position = next;
        Ok(next)
    }
}

pub(super) fn segment_path(directory: &Path, id: RecordingId, base: i64) -> PathBuf {
    directory.join(format!("{}-{base}.rec", id.0))
}

fn open_new(
    directory: &Path,
    id: RecordingId,
    base: i64,
    length: u32,
    sync: SyncLevel,
) -> io::Result<File> {
    let path = segment_path(directory, id, base);
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.set_len(u64::from(length))?;
    sync.sync(&file)?;
    sync.sync_directory(directory)?;
    Ok(file)
}

pub(super) fn validate_header(
    stream: &RecordingSpec,
    frame: FrameHeader,
    position: i64,
    session_matches: bool,
) -> Result<(), StorageError> {
    let term_offset = position & (i64::from(stream.term_length) - 1);
    let term_count = position / i64::from(stream.term_length);
    let expected_term = stream.initial_term_id.wrapping_add(term_count as i32);
    if i64::from(frame.term_offset) != term_offset || frame.term_id != expected_term {
        return Err(FrameError::InvalidPosition.into());
    }
    if frame.stream_id != stream.stream_id
        || (session_matches && frame.session_id != stream.session_id)
    {
        return Err(StorageError::InvalidRecording(
            "frame stream identity does not match recording",
        ));
    }
    if frame.kind == FrameKind::Data && frame.frame_length > stream.mtu_length as usize {
        return Err(FrameError::InvalidLength.into());
    }
    if frame.kind == FrameKind::Padding && !frame.frame_length.is_multiple_of(FRAME_ALIGNMENT) {
        return Err(FrameError::InvalidLength.into());
    }
    if frame.aligned_length()? as i64 > i64::from(stream.term_length) - term_offset {
        return Err(FrameError::InvalidLength.into());
    }
    Ok(())
}

fn advance(position: i64, length: usize) -> Result<i64, FrameError> {
    position
        .checked_add(i64::try_from(length).map_err(|_| FrameError::Overflow)?)
        .ok_or(FrameError::Overflow)
}

type SegmentIndex = BTreeMap<RecordingId, BTreeMap<i64, PathBuf>>;

pub(super) fn index_segments(
    directory: &Path,
    recordings: &[RecordingDescriptor],
) -> Result<SegmentIndex, StorageError> {
    let pending: BTreeSet<_> = recordings.iter().map(|descriptor| descriptor.id).collect();
    let mut index = SegmentIndex::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((id, base)) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".rec"))
            .and_then(|name| name.split_once('-'))
        else {
            continue;
        };
        let Ok(id) = id.parse::<i64>() else { continue };
        let id = RecordingId(id);
        if !pending.contains(&id) {
            continue;
        }
        let path = entry.path();
        let base = base
            .parse::<i64>()
            .map_err(|_| corrupt(&path, "invalid segment base"))?;
        if base < 0 || !entry.file_type()?.is_file() {
            return Err(corrupt(&path, "invalid segment entry"));
        }
        if index
            .entry(id)
            .or_default()
            .insert(base, path.clone())
            .is_some()
        {
            return Err(corrupt(&path, "duplicate segment base"));
        }
    }
    Ok(index)
}

pub(super) fn recover(
    recording: &RecordingDescriptor,
    segments: Option<&BTreeMap<i64, PathBuf>>,
    config: &StorageConfig,
) -> Result<i64, StorageError> {
    let checksum = config.checksum;
    let stream = &recording.stream;
    let first = segment_base_position(
        stream.start_position,
        stream.start_position,
        stream.term_length,
        stream.segment_length,
    )?;
    let Some(segments) = segments else {
        return Ok(stream.start_position);
    };
    // A detached prefix still has ordinary segment names. Only the visible
    // range contributes to the recovered stop position.
    let mut available = segments.range(first..).peekable();
    let mut expected = first;
    let Some((base, path)) = (loop {
        let Some((&base, path)) = available.next() else {
            break None;
        };
        if base != expected {
            return Err(corrupt(path, "visible segments are not contiguous"));
        }
        if available.peek().is_none() {
            break Some((base, path));
        }
        if fs::metadata(path)?.len() != u64::from(stream.segment_length) {
            return Err(corrupt(path, "non-final segment has incorrect length"));
        }
        expected = advance(base, stream.segment_length as usize)?;
    }) else {
        return Ok(stream.start_position);
    };

    if config.repair_incomplete_checksum_tail && stream.start_position < base {
        let directory = path.parent().expect("recording directory");
        let mut cursor = SegmentCursor::new(recording.clone());
        let mut payload = vec![0; stream.mtu_length as usize];
        let mut position = stream.start_position;
        while position < base {
            let frame = cursor.read_at(directory, position, base, &mut payload, checksum)?;
            position = advance(position, frame.header.aligned_length()?)?;
        }
    }
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > u64::from(stream.segment_length) {
        return Err(corrupt(path, "segment is longer than its descriptor"));
    }
    let mut offset = (stream.start_position - base).max(0) as u64;
    let mut last = None;
    let mut bytes = [0; DATA_HEADER_LENGTH];
    let mut payload = checksum.map(|_| vec![0; stream.mtu_length as usize]);
    while offset < size {
        let remaining = size - offset;
        if remaining < 4 {
            break;
        }
        file.read_exact_at(&mut bytes[..4], offset)?;
        let length = i32::from_le_bytes(bytes[..4].try_into().expect("frame length"));
        if length <= 0 {
            break;
        }
        if remaining < DATA_HEADER_LENGTH as u64 {
            break;
        }
        file.read_exact_at(&mut bytes[4..], offset + 4)?;
        let header = FrameHeader::read(&bytes)
            .map_err(|_| corrupt(path, "invalid recording frame header"))?;
        let position = advance(base, offset as usize)?;
        validate_header(stream, header, position, false)
            .map_err(|_| corrupt(path, "invalid recording frame geometry"))?;
        let aligned = header.aligned_length()? as u64;
        if aligned > remaining {
            // A physical EOF makes the incomplete tail unambiguous.
            break;
        }
        if let (Some(checksum), Some(payload)) = (checksum, &mut payload)
            && header.kind == FrameKind::Data
            && let Err(error) = check_payload(&file, path, offset, header, checksum, payload)
        {
            if config.repair_incomplete_checksum_tail
                && matches!(error, StorageError::Corrupt { .. })
                && zero_suffix(&file, offset + aligned, size)?
            {
                let repair = OpenOptions::new().write(true).open(path)?;
                repair.set_len(offset)?;
                repair.set_len(u64::from(stream.segment_length))?;
                config.segment_sync.sync(&repair)?;
                break;
            }
            return Err(error);
        }
        last = Some((header.kind, offset, aligned));
        offset += aligned;
    }
    if checksum.is_none()
        && let Some((FrameKind::Data, start, length)) = last
        && start / RECOVERY_PAGE != (start + length - 1) / RECOVERY_PAGE
        && !last_frame_has_data_after_page_boundary(&file, start, length)?
    {
        return Err(corrupt(
            path,
            "possibly torn page-straddling frame; verify offline",
        ));
    }
    let position = advance(base, offset as usize)?.max(stream.start_position);
    if position > stream.position_limit() {
        return Err(corrupt(path, "recovered position exceeds the stream limit"));
    }
    Ok(position)
}

pub(super) fn check_payload(
    file: &File,
    path: &Path,
    offset: u64,
    header: FrameHeader,
    checksum: Checksum,
    buffer: &mut [u8],
) -> Result<(), StorageError> {
    let size = header.aligned_length()? - DATA_HEADER_LENGTH;
    file.read_exact_at(&mut buffer[..size], offset + DATA_HEADER_LENGTH as u64)?;
    if checksum.digest(&buffer[..size]) != header.session_id as u32 {
        return Err(corrupt(path, "recording frame checksum mismatch"));
    }
    Ok(())
}

fn zero_suffix(file: &File, mut offset: u64, size: u64) -> io::Result<bool> {
    let mut buffer = [0; 4096];
    while offset < size {
        let length = (size - offset).min(buffer.len() as u64) as usize;
        file.read_exact_at(&mut buffer[..length], offset)?;
        if buffer[..length].iter().any(|&byte| byte != 0) {
            return Ok(false);
        }
        offset += length as u64;
    }
    Ok(true)
}

fn last_frame_has_data_after_page_boundary(
    file: &File,
    start: u64,
    length: u64,
) -> io::Result<bool> {
    let end = start + length;
    let mut offset = (start / RECOVERY_PAGE + 1) * RECOVERY_PAGE;
    let mut page = [0; RECOVERY_PAGE as usize];
    while offset < end {
        let size = (end - offset).min(RECOVERY_PAGE) as usize;
        file.read_exact_at(&mut page[..size], offset)?;
        if page[..size].iter().all(|&byte| byte == 0) {
            return Ok(false);
        }
        offset += size as u64;
    }
    Ok(true)
}
