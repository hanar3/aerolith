#![cfg(unix)]

use std::fs::{self, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aerolith_archive::storage::{
    ArchiveStorage, RecordingId, RecordingSpec, StorageConfig, StorageError, SyncLevel,
};

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "aerolith-storage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove test directory");
    }
}

fn stream(start_position: i64) -> RecordingSpec {
    RecordingSpec {
        start_position,
        initial_term_id: 15,
        segment_length: 65_536,
        term_length: 65_536,
        mtu_length: 1024,
        session_id: 33,
        stream_id: 44,
        stripped_channel: "aeron:ipc".to_owned(),
        original_channel: "aeron:ipc?term-length=64k".to_owned(),
        source_identity: "aeron:ipc".to_owned(),
    }
}

fn frame(position: i64, kind: u16, length: i32) -> [u8; 64] {
    let mut bytes = [0; 64];
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    bytes[5] = 0xc0;
    bytes[6..8].copy_from_slice(&kind.to_le_bytes());
    bytes[8..12].copy_from_slice(&((position % 65_536) as i32).to_le_bytes());
    bytes[12..16].copy_from_slice(&33i32.to_le_bytes());
    bytes[16..20].copy_from_slice(&44i32.to_le_bytes());
    bytes[20..24].copy_from_slice(&(15 + (position / 65_536) as i32).to_le_bytes());
    bytes[24..32].copy_from_slice(&17i64.to_le_bytes());
    bytes[32..36].copy_from_slice(b"data");
    bytes
}

#[test]
fn writes_concurrent_recordings_with_sparse_join_padding_and_rollover() {
    let dir = Directory::new();
    let config = StorageConfig {
        catalog_sync: SyncLevel::DataAndMetadata,
        segment_sync: SyncLevel::Data,
        ..StorageConfig::default()
    };
    let mut archive = ArchiveStorage::open(dir.path(), config.clone()).unwrap();
    let late_join = archive.start_recording(stream(65_472)).unwrap();
    let full_stream = archive.start_recording(stream(0)).unwrap();

    let padding = frame(65_472, 0, 64);
    assert_eq!(archive.append(late_join, &padding[..32]).unwrap(), 65_536);
    assert_eq!(archive.append(full_stream, &frame(0, 1, 36)).unwrap(), 64);
    assert_eq!(
        archive.append(late_join, &frame(65_536, 1, 36)).unwrap(),
        65_600
    );
    assert_eq!(archive.stop_recording(late_join).unwrap(), 65_600);
    archive.close().unwrap();

    let first = fs::read(dir.path().join("0-0.rec")).unwrap();
    assert_eq!(first.len(), 65_536);
    assert!(first[..65_472].iter().all(|&byte| byte == 0));
    assert_eq!(&first[65_472..65_504], &padding[..32]);
    assert_eq!(&first[65_504..], &[0; 32]);
    assert_eq!(
        &fs::read(dir.path().join("0-65536.rec")).unwrap()[32..36],
        b"data"
    );

    let archive = ArchiveStorage::open(dir.path(), config).unwrap();
    let descriptors: Vec<_> = archive
        .recordings_from(RecordingId(0), 2)
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(descriptors[0].stop_position, Some(65_600));
    assert_eq!(descriptors[1].stop_position, Some(64));
    assert_eq!(descriptors[0].stream, stream(65_472));
    assert_eq!(descriptors[1].stream, stream(0));
    let mut reader = archive.reader(late_join).unwrap();
    let mut output = [0; 64];
    let padding = reader.next(&mut output).unwrap().unwrap();
    assert_eq!(padding.position, 65_472);
    assert_eq!(padding.bytes.len(), 32);
    assert_eq!(reader.position(), 65_536);
    assert!(matches!(
        reader.next(&mut output[..32]),
        Err(StorageError::BufferTooSmall { required: 64 })
    ));
    assert_eq!(reader.position(), 65_536);
    let data = reader.next(&mut output).unwrap().unwrap();
    assert_eq!(data.header.reserved_value, 17);
    assert_eq!(&data.bytes[32..36], b"data");
    assert!(reader.next(&mut output).unwrap().is_none());
    archive.close().unwrap();
}

#[test]
fn failed_segment_rollover_poisons_writer_and_recovery_keeps_written_frame() {
    let dir = Directory::new();
    let mut archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(65_472)).unwrap();
    let conflicting = dir.path().join("0-65536.rec");
    fs::write(&conflicting, []).unwrap();
    assert!(matches!(
        archive.append(id, &frame(65_472, 1, 36)),
        Err(StorageError::Io(_))
    ));
    assert!(matches!(
        archive.stop_recording(id),
        Err(StorageError::Failed)
    ));
    assert_eq!(archive.recording_position(id), Some(65_472));
    fs::remove_file(conflicting).unwrap();
    drop(archive);

    let recovered = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    assert_eq!(
        recovered.recording(id).unwrap().unwrap().stop_position,
        Some(65_536)
    );
    recovered.close().unwrap();
}

#[test]
fn reopening_unfinished_recording_stops_before_a_physically_truncated_frame() {
    let dir = Directory::new();
    let mut archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(0)).unwrap();
    archive.append(id, &frame(0, 1, 36)).unwrap();
    archive.append(id, &frame(64, 1, 36)).unwrap();
    drop(archive);

    let file = OpenOptions::new()
        .write(true)
        .open(dir.path().join("0-0.rec"))
        .unwrap();
    file.set_len(100).unwrap();
    let mut archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    assert_eq!(
        archive.recording(id).unwrap().unwrap().stop_position,
        Some(64)
    );
    assert_eq!(archive.start_recording(stream(0)).unwrap(), RecordingId(1));
    archive.close().unwrap();
    let archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    assert_eq!(
        archive.recording(id).unwrap().unwrap().stop_position,
        Some(64)
    );
    archive.close().unwrap();
}

#[test]
fn rejects_a_possibly_torn_final_page_straddling_frame() {
    let dir = Directory::new();
    let mut archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(4064)).unwrap();
    archive.append(id, &frame(4064, 1, 36)).unwrap();
    drop(archive);
    let file = OpenOptions::new()
        .write(true)
        .open(dir.path().join("0-0.rec"))
        .unwrap();
    file.write_all_at(&[0; 32], 4096).unwrap();
    assert!(matches!(
        ArchiveStorage::open(dir.path(), StorageConfig::default()),
        Err(StorageError::Corrupt {
            reason: "possibly torn page-straddling frame; verify offline",
            ..
        })
    ));
}

#[test]
fn live_owner_and_invalid_config_are_rejected() {
    let dir = Directory::new();
    let invalid = StorageConfig {
        segment_sync: SyncLevel::Data,
        ..StorageConfig::default()
    };
    assert!(matches!(
        ArchiveStorage::open(dir.path(), invalid),
        Err(StorageError::InvalidConfig(_))
    ));
    let owner = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    assert!(matches!(
        ArchiveStorage::open(dir.path(), StorageConfig::default()),
        Err(StorageError::DirectoryBusy)
    ));
    owner.close().unwrap();
    ArchiveStorage::open(dir.path(), StorageConfig::default())
        .unwrap()
        .close()
        .unwrap();
}

#[test]
fn catalog_refuses_corruption_and_capacity_without_consuming_an_id() {
    let dir = Directory::new();
    let config = StorageConfig {
        max_catalog_bytes: 224,
        ..StorageConfig::default()
    };
    let mut archive = ArchiveStorage::open(dir.path(), config).unwrap();
    let id = archive.start_recording(stream(0)).unwrap();
    assert_eq!(id, RecordingId(0));
    assert!(matches!(
        archive.start_recording(stream(0)),
        Err(StorageError::CatalogFull)
    ));
    archive.close().unwrap();

    let catalog = OpenOptions::new()
        .write(true)
        .open(dir.path().join("archive.catalog"))
        .unwrap();
    catalog.write_all_at(&i32::MAX.to_le_bytes(), 32).unwrap();
    assert!(matches!(
        ArchiveStorage::open(dir.path(), StorageConfig::default()),
        Err(StorageError::Corrupt { .. })
    ));
}

#[test]
fn preserves_reserved_ids_and_grows_catalog_for_variable_descriptors() {
    let dir = Directory::new();
    let archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    archive.close().unwrap();

    // Model interruption after reserving an ID and before publishing entry length.
    let file = OpenOptions::new()
        .write(true)
        .open(dir.path().join("archive.catalog"))
        .unwrap();
    file.write_all_at(&1i64.to_le_bytes(), 8).unwrap();
    file.write_all_at(b"uncommitted descriptor", 64).unwrap();
    drop(file);

    let mut archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    let mut wide = stream(0);
    wide.source_identity = "x".repeat(600_000);
    for expected in [RecordingId(1), RecordingId(2)] {
        let id = archive.start_recording(wide.clone()).unwrap();
        assert_eq!(id, expected);
        archive.stop_recording(id).unwrap();
    }
    archive.close().unwrap();

    assert!(
        fs::metadata(dir.path().join("archive.catalog"))
            .unwrap()
            .len()
            > 1024 * 1024
    );
    let archive = ArchiveStorage::open(dir.path(), StorageConfig::default()).unwrap();
    assert!(archive.recording(RecordingId(0)).unwrap().is_none());
    assert_eq!(
        archive.recording(RecordingId(2)).unwrap().unwrap().stream,
        wide
    );
    archive.close().unwrap();
}
