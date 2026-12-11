//! Positional access to an exclusively owned Aeron Archive directory.
//!
//! Operations perform synchronous filesystem I/O. The owner serializes catalog
//! changes and can interleave writes to several recordings.

mod catalog;
mod catalog_rewrite;
mod checksum;
mod history;
mod inspection;
mod mark;
mod migration;
mod segment;
mod upgrade;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use aerolith_codec::frame::{FrameError, segment_base_position};

use catalog::Catalog;
pub use checksum::Checksum;
pub use history::Verification;
pub use inspection::ArchiveInspection;
use mark::Mark;
use segment::ActiveRecording;
pub(crate) use segment::SegmentCursor;
pub use segment::{EventReader, RecordingReader, StoredFrame};

const NULL: i64 = -1;
const VERSION: i32 = (3 << 16) | (1 << 8);
const FRAME_ALIGNMENT: i64 = aerolith_codec::frame::FRAME_ALIGNMENT as i64;
const INITIAL_CATALOG_BYTES: u64 = 1024 * 1024;
const UPSTREAM_CATALOG_LIMIT: u64 = i32::MAX as u64;

/// A persistent recording identity. IDs are assigned by the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordingId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncLevel {
    None,
    Data,
    DataAndMetadata,
}

impl SyncLevel {
    fn sync(self, file: &File) -> io::Result<()> {
        match self {
            Self::None => Ok(()),
            Self::Data => file.sync_data(),
            Self::DataAndMetadata => file.sync_all(),
        }
    }

    fn rank(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Data => 1,
            Self::DataAndMetadata => 2,
        }
    }

    fn sync_directory(self, directory: &Path) -> io::Result<()> {
        if self != Self::None {
            File::open(directory)?.sync_all()?;
        }
        Ok(())
    }
}

/// Format and durability configuration for an archive directory.
#[derive(Debug, Clone)]
pub struct StorageConfig {
    pub catalog_sync: SyncLevel,
    pub segment_sync: SyncLevel,
    pub checksum: Option<Checksum>,
    /// Permit removal of a checksum-invalid final frame followed only by zeros during explicit recovery.
    pub repair_incomplete_checksum_tail: bool,
    /// Upper bound on catalog file length, including its preallocated tail.
    pub max_catalog_bytes: u64,
    /// Page size from the Media Driver configuration, or 4096 for standalone storage.
    pub file_page_size: u32,
    pub archive_id: i64,
    pub aeron_directory: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            catalog_sync: SyncLevel::None,
            segment_sync: SyncLevel::None,
            checksum: None,
            repair_incomplete_checksum_tail: false,
            max_catalog_bytes: UPSTREAM_CATALOG_LIMIT,
            file_page_size: 4096,
            archive_id: NULL,
            aeron_directory: String::new(),
        }
    }
}

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    InvalidConfig(&'static str),
    InvalidRecording(&'static str),
    InvalidFrame(FrameError),
    Corrupt { path: PathBuf, reason: &'static str },
    Unsupported(&'static str),
    DirectoryBusy,
    CatalogFull,
    UnknownRecording(RecordingId),
    RecordingStopped(RecordingId),
    RecordingActive(RecordingId),
    InvalidPosition(&'static str),
    InvalidBoundary,
    InvalidExtension,
    BufferTooSmall { required: usize },
    Failed,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "archive I/O: {error}"),
            Self::InvalidConfig(reason) => write!(f, "invalid storage configuration: {reason}"),
            Self::InvalidRecording(reason) => write!(f, "invalid recording: {reason}"),
            Self::InvalidFrame(error) => write!(f, "invalid recording frame: {error}"),
            Self::Corrupt { path, reason } => {
                write!(f, "corrupt archive file {}: {reason}", path.display())
            }
            Self::Unsupported(reason) => write!(f, "unsupported archive data: {reason}"),
            Self::DirectoryBusy => f.write_str("archive directory has a live owner"),
            Self::CatalogFull => f.write_str("catalog limit reached"),
            Self::UnknownRecording(id) => write!(f, "unknown recording {}", id.0),
            Self::RecordingStopped(id) => write!(f, "recording {} has stopped", id.0),
            Self::RecordingActive(id) => write!(f, "recording {} is still active", id.0),
            Self::InvalidPosition(reason) => write!(f, "invalid recording position: {reason}"),
            Self::InvalidExtension => {
                f.write_str("extension image does not match recording geometry or stop")
            }
            Self::InvalidBoundary => f.write_str("position is not the start of a recorded frame"),
            Self::BufferTooSmall { required } => {
                write!(f, "frame buffer requires {required} bytes")
            }
            Self::Failed => f.write_str("archive storage failed; close and reopen to recover"),
        }
    }
}

impl Error for StorageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::InvalidFrame(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<FrameError> for StorageError {
    fn from(error: FrameError) -> Self {
        Self::InvalidFrame(error)
    }
}

fn corrupt(path: &Path, reason: &'static str) -> StorageError {
    StorageError::Corrupt {
        path: path.to_path_buf(),
        reason,
    }
}

fn epoch_ms() -> io::Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    i64::try_from(elapsed.as_millis()).map_err(io::Error::other)
}

/// Stream identity and geometry stored by the Archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSpec {
    pub start_position: i64,
    pub initial_term_id: i32,
    pub segment_length: u32,
    pub term_length: u32,
    pub mtu_length: u32,
    pub session_id: i32,
    pub stream_id: i32,
    pub stripped_channel: String,
    pub original_channel: String,
    pub source_identity: String,
}

impl RecordingSpec {
    /// Defaults for recording application payloads directly into storage.
    ///
    /// Uses a zero start position, 64 KiB terms and segments, and a 1 KiB MTU
    /// (up to 992 payload bytes per event). The IPC channel strings are catalog
    /// metadata. This constructor does not open a driver connection.
    pub fn embedded(stream_id: i32) -> Self {
        Self {
            start_position: 0,
            initial_term_id: 0,
            term_length: 65_536,
            segment_length: 65_536,
            mtu_length: 1024,
            session_id: 0,
            stream_id,
            stripped_channel: "aeron:ipc".into(),
            original_channel: "aeron:ipc?term-length=64k|mtu=1024".into(),
            source_identity: "embedded".into(),
        }
    }

    fn position_limit(&self) -> i64 {
        i64::from(self.term_length) << 31
    }

    fn validate(&self) -> Result<(), StorageError> {
        if self.start_position > self.position_limit() {
            return Err(StorageError::InvalidRecording(
                "start position exceeds the stream limit",
            ));
        }
        if self.start_position % FRAME_ALIGNMENT != 0 {
            return Err(StorageError::InvalidRecording(
                "start position must be frame-aligned",
            ));
        }
        segment_base_position(
            self.start_position,
            self.start_position,
            self.term_length,
            self.segment_length,
        )?;
        if self.mtu_length <= FRAME_ALIGNMENT as u32
            || self.mtu_length > 65_504
            || self.mtu_length > self.term_length
            || !self.mtu_length.is_multiple_of(FRAME_ALIGNMENT as u32)
        {
            return Err(StorageError::InvalidRecording(
                "MTU must be frame-aligned and fit the term",
            ));
        }
        if !self.stripped_channel.is_ascii()
            || !self.original_channel.is_ascii()
            || !self.source_identity.is_ascii()
        {
            return Err(StorageError::InvalidRecording(
                "descriptor strings must be ASCII",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingDescriptor {
    pub id: RecordingId,
    pub start_timestamp_ms: i64,
    pub stop_timestamp_ms: Option<i64>,
    pub stop_position: Option<i64>,
    pub stream: RecordingSpec,
}

/// Owns a directory's mark, catalog, and active recording writers.
pub struct ArchiveStorage {
    directory: PathBuf,
    config: StorageConfig,
    catalog: Catalog,
    active: BTreeMap<RecordingId, ActiveRecording>,
    event_frame: Vec<u8>,
    failed: bool,
    mark: Mark,
}

impl ArchiveStorage {
    pub(crate) fn archive_id(&self) -> i64 {
        self.config.archive_id
    }

    /// Opens a directory and recovers unfinished recordings before signaling readiness.
    /// Opened Java archives must use the pinned modern layout and matching checksum mode.
    pub fn open(directory: impl AsRef<Path>, config: StorageConfig) -> Result<Self, StorageError> {
        if config.repair_incomplete_checksum_tail && config.checksum.is_none() {
            return Err(StorageError::InvalidConfig(
                "tail repair requires a checksum",
            ));
        }
        if config.catalog_sync.rank() < config.segment_sync.rank() {
            return Err(StorageError::InvalidConfig(
                "catalog sync must be at least segment sync",
            ));
        }
        if !(32..=UPSTREAM_CATALOG_LIMIT).contains(&config.max_catalog_bytes) {
            return Err(StorageError::InvalidConfig(
                "invalid catalog capacity limit",
            ));
        }
        if !(4096..=1 << 30).contains(&config.file_page_size)
            || !config.file_page_size.is_power_of_two()
        {
            return Err(StorageError::InvalidConfig("invalid mark file page size"));
        }
        if !config.aeron_directory.is_ascii() || config.aeron_directory.len() > 4096 {
            return Err(StorageError::InvalidConfig(
                "Aeron directory must fit the ASCII mark header",
            ));
        }
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory)?;
        if directory.join("archive-mark.lnk").try_exists()? {
            return Err(StorageError::Unsupported("separate mark-file directories"));
        }

        let mut mark = Mark::claim(&directory)?;
        mark.begin(&directory, &config)?;
        catalog_rewrite::discard_stage(&directory)?;
        let mut catalog = Catalog::open(&directory, &config)?;
        migration::finish(&directory, &catalog, config.catalog_sync)?;
        let pending = catalog.pending_recordings()?;
        if !pending.is_empty() {
            let segments = segment::index_segments(&directory, &pending)?;
            let mut recovered = Vec::with_capacity(pending.len());
            for recording in pending {
                let stop = segment::recover(&recording, segments.get(&recording.id), &config)?;
                recovered.push((recording.id, stop));
            }
            let timestamp = epoch_ms()?;
            for (id, stop) in recovered {
                catalog.stop(id, stop, timestamp)?;
            }
        }
        mark.signal_ready()?;
        Ok(Self {
            directory,
            config,
            catalog,
            active: BTreeMap::new(),
            event_frame: Vec::new(),
            failed: false,
            mark,
        })
    }

    pub fn recording(&self, id: RecordingId) -> Result<Option<RecordingDescriptor>, StorageError> {
        self.catalog.recording(id)
    }

    /// Lists valid descriptors from the requested ID without reading the full catalog into memory.
    pub fn recordings_from(
        &self,
        id: RecordingId,
        limit: usize,
    ) -> impl Iterator<Item = Result<RecordingDescriptor, StorageError>> + '_ {
        self.catalog.recordings_from(id, limit)
    }

    pub(crate) fn latest_in_range(
        &self,
        first: RecordingId,
        last: RecordingId,
    ) -> Result<Option<RecordingDescriptor>, StorageError> {
        self.catalog.latest_in_range(first, last)
    }

    pub(crate) fn read_replay_frame<'a>(
        &self,
        cursor: &mut SegmentCursor,
        position: i64,
        recorded_position: i64,
        output: &'a mut [u8],
    ) -> Result<StoredFrame<'a>, StorageError> {
        self.check_health()?;
        cursor.read_at(
            &self.directory,
            position,
            recorded_position,
            output,
            self.config.checksum,
        )
    }

    /// Opens a cursor over a stopped recording. The reader borrows directory
    /// ownership and consumes caller-provided buffers without allocating per frame.
    pub fn reader(&self, id: RecordingId) -> Result<RecordingReader<'_>, StorageError> {
        self.check_health()?;
        let descriptor = self
            .catalog
            .recording(id)?
            .ok_or(StorageError::UnknownRecording(id))?;
        RecordingReader::new(&self.directory, descriptor, self.config.checksum)
    }

    /// Opens a reader over the payloads of a stopped, unfragmented recording.
    /// Allocates a reusable buffer sized to the recording MTU.
    pub fn event_reader(&self, id: RecordingId) -> Result<EventReader<'_>, StorageError> {
        Ok(EventReader::new(self.reader(id)?))
    }

    pub(crate) fn prepare_replica(
        &mut self,
        source: &RecordingDescriptor,
    ) -> Result<RecordingId, StorageError> {
        self.check_health()?;
        source.stream.validate()?;
        let result = (|| {
            let id = self
                .catalog
                .add(&source.stream, source.start_timestamp_ms)?;
            self.catalog
                .stop(id, source.stream.start_position, source.start_timestamp_ms)?;
            Ok(id)
        })();
        result.or_else(|error| self.write_failure(error))
    }

    /// Creates a new descriptor and first segment for the supplied stream.
    pub fn start_recording(&mut self, stream: RecordingSpec) -> Result<RecordingId, StorageError> {
        self.check_health()?;
        stream.validate()?;
        let id = match self.catalog.add(&stream, epoch_ms()?) {
            Ok(id) => id,
            Err(error) => return self.write_failure(error),
        };
        let writer =
            match ActiveRecording::start(&self.directory, id, stream, self.config.segment_sync) {
                Ok(writer) => writer,
                Err(error) => return self.write_failure(error),
            };
        self.active.insert(id, writer);
        Ok(id)
    }

    /// Appends one contiguous data block or one padding header, from a single term.
    /// Returns the new written position after the configured synchronization succeeds.
    pub fn append(&mut self, id: RecordingId, block: &[u8]) -> Result<i64, StorageError> {
        self.check_health()?;
        let Some(writer) = self.active.get_mut(&id) else {
            return Err(self.inactive(id));
        };
        match writer.append(
            &self.directory,
            id,
            block,
            self.config.segment_sync,
            self.config.checksum,
        ) {
            Ok(position) => Ok(position),
            Err(error) => self.write_failure(error),
        }
    }

    /// Appends one application event without a Media Driver. Aerolith supplies
    /// the frame header, alignment and any padding needed to roll to a new term.
    /// Payloads must fit in one frame (recording MTU minus the 32-byte header).
    /// Returns the written position after the configured synchronization succeeds.
    pub fn append_event(&mut self, id: RecordingId, payload: &[u8]) -> Result<i64, StorageError> {
        self.check_health()?;
        let Some(writer) = self.active.get_mut(&id) else {
            return Err(self.inactive(id));
        };
        writer
            .append_event(
                &self.directory,
                id,
                payload,
                &mut self.event_frame,
                self.config.segment_sync,
                self.config.checksum,
            )
            .or_else(|error| self.write_failure(error))
    }

    pub fn stop_recording(&mut self, id: RecordingId) -> Result<i64, StorageError> {
        self.check_health()?;
        let Some(writer) = self.active.get(&id) else {
            return Err(self.inactive(id));
        };
        let position = writer.position();
        if let Err(error) = self.catalog.stop(id, position, epoch_ms()?) {
            return self.write_failure(error);
        }
        self.active.remove(&id);
        Ok(position)
    }

    pub(crate) fn active_recording_count(&self) -> usize {
        self.active.len()
    }

    /// Reports the written position while a recording is active.
    pub fn recording_position(&self, id: RecordingId) -> Option<i64> {
        self.active.get(&id).map(ActiveRecording::position)
    }

    /// Stops active recordings, flushes the catalog and releases the directory.
    /// On failure, unfinished descriptors are recovered on the next open.
    pub fn close(mut self) -> Result<(), StorageError> {
        self.check_health()?;
        while let Some((&id, _)) = self.active.first_key_value() {
            self.stop_recording(id)?;
        }
        self.catalog.close()?;
        self.mark.close()
    }

    fn check_health(&self) -> Result<(), StorageError> {
        if self.failed || !self.mark.healthy() {
            Err(StorageError::Failed)
        } else {
            Ok(())
        }
    }

    fn inactive(&self, id: RecordingId) -> StorageError {
        if self.catalog.contains(id) {
            StorageError::RecordingStopped(id)
        } else {
            StorageError::UnknownRecording(id)
        }
    }

    fn write_failure<T>(&mut self, error: StorageError) -> Result<T, StorageError> {
        if matches!(error, StorageError::Io(_) | StorageError::Corrupt { .. }) {
            self.failed = true;
        }
        Err(error)
    }
}
