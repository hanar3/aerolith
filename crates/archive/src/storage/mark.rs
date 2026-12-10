//! Archive format heartbeat and cooperative directory ownership.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use aerolith_codec::{MARK_SCHEMA_ID, Message, encode, template};

use super::{NULL, StorageConfig, StorageError, VERSION, corrupt, epoch_ms};

const HEADER_LENGTH: usize = 8 * 1024;
const ERROR_BUFFER_LENGTH: usize = 1024 * 1024;
const READY_VERSION_OFFSET: u64 = 8;
const ACTIVITY_OFFSET: u64 = 16;
const LIVENESS_TIMEOUT_MS: i64 = 10_000;

pub(super) struct Mark {
    file: File,
    initialized: bool,
    error_buffer_length: u64,
    lease: Option<(Sender<()>, JoinHandle<io::Result<()>>)>,
}

impl Mark {
    pub(super) fn claim(directory: &Path) -> Result<Self, StorageError> {
        let path = directory.join("archive-mark.dat");
        let (file, created) = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => (file, true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (
                OpenOptions::new().read(true).write(true).open(&path)?,
                false,
            ),
            Err(error) => return Err(error.into()),
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StorageError::DirectoryBusy),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }

        Self::check_owner(file, &path, created)
    }

    pub(super) fn inspect(directory: &Path) -> Result<Self, StorageError> {
        let path = directory.join("archive-mark.dat");
        let file = File::open(&path)?;
        match file.try_lock_shared() {
            Ok(()) => Self::check_owner(file, &path, false),
            Err(TryLockError::WouldBlock) => Err(StorageError::DirectoryBusy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn check_owner(file: File, path: &Path, created: bool) -> Result<Self, StorageError> {
        let metadata = file.metadata()?;
        let length = metadata.len();
        if !created
            && length == 0
            && metadata.modified()?.elapsed().unwrap_or_default()
                <= Duration::from_millis(LIVENESS_TIMEOUT_MS as u64)
        {
            return Err(StorageError::DirectoryBusy);
        }
        let mut error_buffer_length = ERROR_BUFFER_LENGTH as u64;
        if length != 0 {
            if length < HEADER_LENGTH as u64 {
                return Err(corrupt(path, "mark header is truncated"));
            }
            let mut bytes = [0; HEADER_LENGTH];
            file.read_exact_at(&mut bytes, 0)?;
            let header = aerolith_codec::Header::read(&bytes)
                .map_err(|_| corrupt(path, "invalid mark header"))?;
            if header.schema_id != MARK_SCHEMA_ID
                || header.template_id != 200
                || header.version != 2
            {
                return Err(StorageError::Unsupported("mark header version"));
            }
            let (message, _) =
                Message::decode_body(header, &bytes[aerolith_codec::HEADER_LENGTH..])
                    .map_err(|_| corrupt(path, "invalid mark body"))?;
            let version = message.fixed(0).expect("mark version");
            if version != 0
                && (version >> 16 != i64::from(VERSION >> 16) || version > i64::from(VERSION))
            {
                return Err(StorageError::Unsupported("mark file version"));
            }
            let heartbeat = message.fixed(1).expect("mark timestamp");
            if heartbeat > 0 && epoch_ms()?.saturating_sub(heartbeat) <= LIVENESS_TIMEOUT_MS {
                return Err(StorageError::DirectoryBusy);
            }
            // Retain diagnostic logs if the previous owner left any.
            let error_offset = message.fixed(7).expect("mark header length");
            let error_length = message.fixed(8).expect("mark error length");
            if error_offset != HEADER_LENGTH as i64
                || !(ERROR_BUFFER_LENGTH as i64..i64::from(i32::MAX) - HEADER_LENGTH as i64)
                    .contains(&error_length)
                || length < HEADER_LENGTH as u64 + error_length as u64
            {
                return Err(StorageError::Unsupported("mark error buffer geometry"));
            }
            error_buffer_length = error_length as u64;
        }
        Ok(Self {
            file,
            initialized: false,
            error_buffer_length,
            lease: None,
        })
    }

    pub(super) fn begin(
        &mut self,
        directory: &Path,
        config: &StorageConfig,
    ) -> Result<(), StorageError> {
        let now = epoch_ms()?;
        let layout = template(MARK_SCHEMA_ID, 200).expect("pinned mark layout");
        let mut bytes = [0; HEADER_LENGTH];
        encode(
            &mut bytes,
            layout,
            &[
                0,
                now,
                now,
                i64::from(std::process::id()),
                10,
                10,
                30,
                HEADER_LENGTH as i64,
                self.error_buffer_length as i64,
                config.archive_id,
            ],
            &[
                b"",
                b"aeron:ipc?term-length=64k",
                b"",
                config.aeron_directory.as_bytes(),
            ],
        )
        .map_err(|_| StorageError::InvalidConfig("mark header encoding"))?;
        let page = u64::from(config.file_page_size);
        let size = (HEADER_LENGTH as u64 + self.error_buffer_length + page - 1) & !(page - 1);
        self.file.set_len(size)?;
        self.file.write_all_at(&bytes, 0)?;
        self.initialized = true;
        self.file.sync_all()?;
        config.catalog_sync.sync_directory(directory)?;

        let heartbeat_file = self.file.try_clone()?;
        let (stop, receiver) = mpsc::channel();
        let heartbeat = thread::Builder::new()
            .name("archive-mark".into())
            .spawn(move || {
                loop {
                    match receiver.recv_timeout(Duration::from_secs(1)) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(RecvTimeoutError::Timeout) => {
                            heartbeat_file
                                .write_all_at(&epoch_ms()?.to_le_bytes(), ACTIVITY_OFFSET)?;
                        }
                    }
                }
            })?;
        self.lease = Some((stop, heartbeat));
        Ok(())
    }

    pub(super) fn signal_ready(&self) -> Result<(), StorageError> {
        self.file
            .write_all_at(&VERSION.to_le_bytes(), READY_VERSION_OFFSET)?;
        self.file.sync_all()?;
        Ok(())
    }

    pub(super) fn healthy(&self) -> bool {
        self.lease
            .as_ref()
            .is_some_and(|(_, task)| !task.is_finished())
    }

    pub(super) fn close(&mut self) -> Result<(), StorageError> {
        let heartbeat = self.lease.take().map(|(stop, thread)| {
            drop(stop);
            thread
                .join()
                .map_err(|_| io::Error::other("mark heartbeat worker panicked"))?
        });
        if self.initialized {
            self.file
                .write_all_at(&NULL.to_le_bytes(), ACTIVITY_OFFSET)?;
            self.signal_ready()?;
            self.initialized = false;
        }
        if let Some(result) = heartbeat {
            result?;
        }
        Ok(())
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        // Explicit close surfaces I/O failures. Drop remains best-effort.
        let _ = self.close();
    }
}
