//! Aeron major-3 catalog framing. The index retains offsets, not descriptor strings.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use aerolith_codec::{ARCHIVE_SCHEMA_ID, HEADER_LENGTH, Header, Message, encode, template};

use super::{
    FRAME_ALIGNMENT, INITIAL_CATALOG_BYTES, NULL, RecordingDescriptor, RecordingId, RecordingSpec,
    StorageConfig, StorageError, SyncLevel, VERSION, corrupt,
};

const HEADER_BYTES: u64 = 32;
const ENTRY_HEADER_BYTES: u64 = 32;
const DEFAULT_ALIGNMENT: u64 = 64;
const MAX_ENTRY_BYTES: u64 = 1024 * 1024;
const RECORDING_TEMPLATE: u16 = 22;
const VALID: i32 = 1;
const DELETED: i32 = 2;

#[derive(Clone, Copy)]
struct Entry {
    offset: u64,
    body_len: u64,
}

pub(super) struct Catalog {
    file: File,
    path: PathBuf,
    index: BTreeMap<RecordingId, Entry>,
    deleted: BTreeSet<RecordingId>,
    next_id: i64,
    end: u64,
    capacity: u64,
    max_bytes: u64,
    alignment: u64,
    sync: SyncLevel,
}

impl Catalog {
    pub(super) fn open(directory: &Path, config: &StorageConfig) -> Result<Self, StorageError> {
        let path = directory.join("archive.catalog");
        let (file, created) = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => (file, true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (
                OpenOptions::new().read(true).write(true).open(&path)?,
                false,
            ),
            Err(error) => return Err(error.into()),
        };
        if created {
            let initial_length = INITIAL_CATALOG_BYTES.min(config.max_catalog_bytes);
            let mut header = [0; HEADER_BYTES as usize];
            header[..4].copy_from_slice(&VERSION.to_le_bytes());
            header[4..8].copy_from_slice(&(HEADER_BYTES as i32).to_le_bytes());
            header[16..20].copy_from_slice(&(DEFAULT_ALIGNMENT as i32).to_le_bytes());
            file.set_len(initial_length)?;
            file.write_all_at(&header, 0)?;
            config.catalog_sync.sync(&file)?;
            config.catalog_sync.sync_directory(directory)?;
        }

        Self::read_catalog(path, file, config.max_catalog_bytes, config.catalog_sync)
    }

    pub(super) fn inspect(directory: &Path) -> Result<Self, StorageError> {
        let path = directory.join("archive.catalog");
        let file = File::open(&path)?;
        Self::read_catalog(path, file, super::UPSTREAM_CATALOG_LIMIT, SyncLevel::None)
    }

    fn read_catalog(
        path: PathBuf,
        file: File,
        max_bytes: u64,
        sync: SyncLevel,
    ) -> Result<Self, StorageError> {
        let capacity = file.metadata()?.len();
        if capacity < HEADER_BYTES {
            return Err(corrupt(&path, "catalog header is truncated"));
        }
        if capacity > max_bytes {
            return Err(StorageError::CatalogFull);
        }
        let mut header = [0; HEADER_BYTES as usize];
        file.read_exact_at(&mut header, 0)?;
        let version = i32::from_le_bytes(header[..4].try_into().expect("version field"));
        if version >> 16 != VERSION >> 16 || version > VERSION {
            return Err(StorageError::Unsupported("catalog version"));
        }
        if i32::from_le_bytes(header[4..8].try_into().expect("catalog header length"))
            != HEADER_BYTES as i32
        {
            return Err(corrupt(&path, "invalid catalog header length"));
        }
        let next_id = i64::from_le_bytes(header[8..16].try_into().expect("next recording ID"));
        let alignment =
            u32::from_le_bytes(header[16..20].try_into().expect("catalog alignment")) as u64;
        if alignment == 0 {
            return Err(StorageError::Unsupported("legacy catalog alignment"));
        }
        if !(32..=4096).contains(&alignment) || !alignment.is_power_of_two() {
            return Err(corrupt(&path, "invalid catalog alignment"));
        }

        let mut catalog = Self {
            file,
            path,
            index: BTreeMap::new(),
            deleted: BTreeSet::new(),
            next_id,
            end: HEADER_BYTES,
            capacity,
            max_bytes,
            alignment,
            sync,
        };
        catalog.scan()?;
        Ok(catalog)
    }

    fn scan(&mut self) -> Result<(), StorageError> {
        let mut previous = NULL;
        let mut length = [0; 4];
        while self.capacity - self.end >= 4 {
            self.file.read_exact_at(&mut length, self.end)?;
            let body_len = i32::from_le_bytes(length);
            if body_len == 0 {
                break;
            }
            let body_len = u64::try_from(body_len)
                .map_err(|_| corrupt(&self.path, "negative descriptor length"))?;
            let frame_len = align(ENTRY_HEADER_BYTES + body_len, self.alignment);
            if body_len < 80 || frame_len > self.capacity - self.end {
                return Err(corrupt(&self.path, "descriptor extends past catalog"));
            }
            if frame_len > MAX_ENTRY_BYTES {
                return Err(StorageError::Unsupported("descriptor exceeds 1 MiB"));
            }
            let entry = Entry {
                offset: self.end,
                body_len,
            };
            let mut prefix = [0; (ENTRY_HEADER_BYTES + 24) as usize];
            self.file.read_exact_at(&mut prefix, self.end)?;
            let state = i32::from_le_bytes(prefix[4..8].try_into().expect("descriptor state"));
            let checksum =
                i32::from_le_bytes(prefix[8..12].try_into().expect("descriptor checksum"));
            let id = i64::from_le_bytes(prefix[48..56].try_into().expect("recording ID"));
            if id <= previous {
                return Err(corrupt(
                    &self.path,
                    "recording IDs are not strictly increasing",
                ));
            }
            match state {
                VALID => {
                    if checksum != 0 {
                        return Err(StorageError::Unsupported("checksummed catalog"));
                    }
                    self.read(entry)?;
                    self.index.insert(RecordingId(id), entry);
                }
                DELETED => {
                    self.deleted.insert(RecordingId(id));
                }
                0 => {}
                _ => return Err(corrupt(&self.path, "unknown descriptor state")),
            }
            previous = id;
            self.end += frame_len;
        }
        let floor = previous.checked_add(1).ok_or(StorageError::CatalogFull)?;
        if self.next_id == 0 {
            self.next_id = floor;
        } else if self.next_id < floor {
            return Err(corrupt(
                &self.path,
                "next recording ID is below the last entry",
            ));
        }
        Ok(())
    }

    pub(super) fn add(
        &mut self,
        stream: &RecordingSpec,
        timestamp: i64,
    ) -> Result<RecordingId, StorageError> {
        let id = RecordingId(self.next_id);
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or(StorageError::CatalogFull)?;
        let fields = descriptor_layout();
        let variable = [
            stream.stripped_channel.as_bytes(),
            stream.original_channel.as_bytes(),
            stream.source_identity.as_bytes(),
        ];
        let variable_len = variable
            .iter()
            .try_fold(0u64, |size, field| size.checked_add(4 + field.len() as u64))
            .ok_or(StorageError::CatalogFull)?;
        let frame_len = align(
            ENTRY_HEADER_BYTES + u64::from(fields.block_length) + variable_len,
            self.alignment,
        );
        if frame_len > MAX_ENTRY_BYTES {
            return Err(StorageError::InvalidRecording("descriptor exceeds 1 MiB"));
        }
        let body_len = frame_len - ENTRY_HEADER_BYTES;
        let new_end = self
            .end
            .checked_add(frame_len)
            .ok_or(StorageError::CatalogFull)?;
        if new_end > self.max_bytes {
            return Err(StorageError::CatalogFull);
        }
        let mut bytes = vec![0; frame_len as usize];
        let body_offset = ENTRY_HEADER_BYTES as usize;
        encode(
            &mut bytes[body_offset - HEADER_LENGTH..],
            fields,
            &[
                0,
                0,
                id.0,
                timestamp,
                NULL,
                stream.start_position,
                NULL,
                i64::from(stream.initial_term_id),
                i64::from(stream.segment_length),
                i64::from(stream.term_length),
                i64::from(stream.mtu_length),
                i64::from(stream.session_id),
                i64::from(stream.stream_id),
            ],
            &variable,
        )
        .map_err(|_| StorageError::InvalidRecording("descriptor encoding"))?;
        bytes[body_offset - HEADER_LENGTH..body_offset].fill(0);
        bytes[4..8].copy_from_slice(&VALID.to_le_bytes());

        if new_end > self.capacity {
            let new_capacity = self
                .capacity
                .saturating_mul(2)
                .max(new_end)
                .min(self.max_bytes);
            self.file.set_len(new_capacity)?;
            self.capacity = new_capacity;
        }
        // On a crash before the length is published, the reserved ID becomes a gap.
        // The reference permits gaps but rejects a positive next ID below the last visible entry.
        self.file.write_all_at(&next_id.to_le_bytes(), 8)?;
        self.file.write_all_at(&bytes, self.end)?;
        if self.capacity - new_end >= 4 {
            // A retry after a crash may use less space than the uncommitted entry.
            self.file.write_all_at(&[0; 4], new_end)?;
        }
        self.sync.sync(&self.file)?;
        self.file
            .write_all_at(&(body_len as i32).to_le_bytes(), self.end)?;
        self.sync.sync(&self.file)?;
        self.index.insert(
            id,
            Entry {
                offset: self.end,
                body_len,
            },
        );
        self.end = new_end;
        self.next_id = next_id;
        Ok(id)
    }

    pub(super) fn stop(
        &mut self,
        id: RecordingId,
        position: i64,
        timestamp: i64,
    ) -> Result<(), StorageError> {
        let entry = self
            .index
            .get(&id)
            .ok_or(StorageError::UnknownRecording(id))?;
        let offset = entry.offset + ENTRY_HEADER_BYTES;
        let layout = descriptor_layout();
        self.file.write_all_at(
            &timestamp.to_le_bytes(),
            offset + layout.fixed[4].offset as u64,
        )?;
        // If a crash still leaves an unknown position, recovery recomputes the boundary.
        self.file.write_all_at(
            &position.to_le_bytes(),
            offset + layout.fixed[6].offset as u64,
        )?;
        self.sync.sync(&self.file)?;
        Ok(())
    }

    pub(super) fn set_start(&self, id: RecordingId, position: i64) -> Result<(), StorageError> {
        self.set_position(id, 5, position)
    }

    pub(super) fn set_stop(&self, id: RecordingId, position: i64) -> Result<(), StorageError> {
        self.set_position(id, 6, position)
    }

    fn set_position(
        &self,
        id: RecordingId,
        index: usize,
        position: i64,
    ) -> Result<(), StorageError> {
        let entry = self
            .index
            .get(&id)
            .ok_or(StorageError::UnknownRecording(id))?;
        let field = &descriptor_layout().fixed[index];
        self.file.write_all_at(
            &position.to_le_bytes(),
            entry.offset + ENTRY_HEADER_BYTES + field.offset as u64,
        )?;
        self.sync.sync(&self.file)?;
        Ok(())
    }

    pub(super) fn tombstone(&mut self, id: RecordingId) -> Result<(), StorageError> {
        let entry = self
            .index
            .get(&id)
            .ok_or(StorageError::UnknownRecording(id))?;
        self.file
            .write_all_at(&DELETED.to_le_bytes(), entry.offset + 4)?;
        self.sync.sync(&self.file)?;
        self.index.remove(&id);
        self.deleted.insert(id);
        Ok(())
    }

    pub(super) fn is_deleted(&self, id: RecordingId) -> bool {
        self.deleted.contains(&id)
    }

    pub(super) fn contains(&self, id: RecordingId) -> bool {
        self.index.contains_key(&id)
    }

    pub(super) fn recording(
        &self,
        id: RecordingId,
    ) -> Result<Option<RecordingDescriptor>, StorageError> {
        self.index
            .get(&id)
            .map(|&entry| self.read(entry))
            .transpose()
    }

    pub(super) fn recordings_from(
        &self,
        id: RecordingId,
        limit: usize,
    ) -> impl Iterator<Item = Result<RecordingDescriptor, StorageError>> + '_ {
        self.index
            .range(id..)
            .take(limit)
            .map(|(_, &entry)| self.read(entry))
    }

    pub(super) fn latest_in_range(
        &self,
        first: RecordingId,
        last: RecordingId,
    ) -> Result<Option<RecordingDescriptor>, StorageError> {
        if first > last {
            return Ok(None);
        }
        self.index
            .range(first..=last)
            .next_back()
            .map(|(_, &entry)| self.read(entry))
            .transpose()
    }

    pub(super) fn pending_recordings(&self) -> Result<Vec<RecordingDescriptor>, StorageError> {
        let mut pending = Vec::new();
        let stop_offset = descriptor_layout().fixed[6].offset as u64;
        for &entry in self.index.values() {
            let mut bytes = [0; 8];
            self.file
                .read_exact_at(&mut bytes, entry.offset + ENTRY_HEADER_BYTES + stop_offset)?;
            if i64::from_le_bytes(bytes) == NULL {
                pending.push(self.read(entry)?);
            }
        }
        Ok(pending)
    }

    fn read(&self, entry: Entry) -> Result<RecordingDescriptor, StorageError> {
        let mut body = vec![0; entry.body_len as usize];
        self.file
            .read_exact_at(&mut body, entry.offset + ENTRY_HEADER_BYTES)?;
        let layout = descriptor_layout();
        let header = Header {
            block_length: layout.block_length,
            template_id: layout.id,
            schema_id: layout.schema_id,
            version: layout.schema_version,
        };
        let (decoded, _) = Message::decode_body(header, &body)
            .map_err(|_| corrupt(&self.path, "invalid descriptor encoding"))?;
        let scalar = |index| decoded.fixed(index).expect("fixed descriptor layout");
        let mut variable = decoded.variable().map(|value| {
            let bytes = value.expect("current descriptor has all variable fields");
            if !bytes.is_ascii() {
                return Err(corrupt(&self.path, "descriptor string is not ASCII"));
            }
            String::from_utf8(bytes.to_vec())
                .map_err(|_| corrupt(&self.path, "invalid descriptor string"))
        });
        let stream = RecordingSpec {
            start_position: scalar(5),
            initial_term_id: scalar(7) as i32,
            segment_length: scalar(8) as u32,
            term_length: scalar(9) as u32,
            mtu_length: scalar(10) as u32,
            session_id: scalar(11) as i32,
            stream_id: scalar(12) as i32,
            stripped_channel: variable.next().expect("stripped channel")?,
            original_channel: variable.next().expect("original channel")?,
            source_identity: variable.next().expect("source identity")?,
        };
        stream
            .validate()
            .map_err(|_| corrupt(&self.path, "invalid recording geometry"))?;
        let position = scalar(6);
        if position != NULL
            && (position < stream.start_position
                || position > stream.position_limit()
                || position % FRAME_ALIGNMENT != 0)
        {
            return Err(corrupt(&self.path, "invalid stop position"));
        }
        let timestamp = scalar(4);
        Ok(RecordingDescriptor {
            id: RecordingId(scalar(2)),
            start_timestamp_ms: scalar(3),
            stop_timestamp_ms: (timestamp != NULL).then_some(timestamp),
            stop_position: (position != NULL).then_some(position),
            stream,
        })
    }

    pub(super) fn close(&self) -> Result<(), StorageError> {
        // Upstream forces the catalog mapping even with sync level zero on clean close.
        self.file.sync_data()?;
        Ok(())
    }
}

fn descriptor_layout() -> &'static aerolith_codec::Template {
    template(ARCHIVE_SCHEMA_ID, RECORDING_TEMPLATE).expect("pinned descriptor layout")
}

fn align(size: u64, alignment: u64) -> u64 {
    (size + alignment - 1) & !(alignment - 1)
}
