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

fn history_fixture(archive: &mut ArchiveStorage) -> RecordingId {
    let id = archive.start_recording(stream(65_472)).unwrap();
    for position in [65_472, 65_536, 65_600] {
        archive.append(id, &frame(position, 1, 36)).unwrap();
    }
    assert_eq!(archive.stop_recording(id).unwrap(), 65_664);
    id
}

#[test]
fn history_edits_preserve_sparse_start_and_clear_the_truncated_tail() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    assert!(matches!(
        archive.truncate_recording(id, 65_568),
        Err(StorageError::InvalidBoundary)
    ));
    assert_eq!(archive.verify_recording(id).unwrap().frames, 3);

    let first = directory.path().join("0-0.rec");
    archive.detach_segments(id, 65_536).unwrap();
    assert!(first.is_file());
    assert_eq!(archive.verify_recording(id).unwrap().frames, 2);
    assert_eq!(archive.attach_segments(id).unwrap(), 1);
    assert_eq!(
        archive
            .recording(id)
            .unwrap()
            .unwrap()
            .stream
            .start_position,
        65_472
    );

    assert_eq!(archive.truncate_recording(id, 65_600).unwrap(), 0);
    assert_eq!(archive.truncate_recording(id, 65_600).unwrap(), 0);
    let tail = fs::read(directory.path().join("0-65536.rec")).unwrap();
    assert_eq!(tail.len(), 65_536);
    assert_eq!(&tail[32..36], b"data");
    assert!(tail[64..].iter().all(|&byte| byte == 0));
    assert_eq!(archive.verify_recording(id).unwrap().frames, 2);

    assert_eq!(archive.purge_segments(id, 65_536).unwrap(), 1);
    assert!(!first.exists());
    assert_eq!(archive.attach_segments(id).unwrap(), 0);
    assert_eq!(archive.verify_recording(id).unwrap().frames, 1);
    assert_eq!(archive.purge_recording(id).unwrap(), 1);
    assert!(archive.reader(id).is_err());
    archive.close().unwrap();

    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert_eq!(archive.purge_recording(id).unwrap(), 0);
    assert!(archive.recording(id).unwrap().is_none());
    assert_eq!(archive.start_recording(stream(0)).unwrap(), RecordingId(1));
    archive.close().unwrap();
}

#[test]
fn read_only_inspection_holds_a_shared_mark_and_detects_corruption() {
    use aerolith_archive::storage::ArchiveInspection;

    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    assert!(matches!(
        ArchiveInspection::open(directory.path()),
        Err(StorageError::DirectoryBusy)
    ));
    archive.close().unwrap();

    let mark = directory.path().join("archive-mark.dat");
    let before = fs::read(&mark).unwrap();
    let inspector = ArchiveInspection::open(directory.path()).unwrap();
    assert_eq!(inspector.recordings().count(), 1);
    assert_eq!(
        inspector.verify_recording(id).unwrap().stop_position,
        65_664
    );
    assert!(matches!(
        ArchiveStorage::open(directory.path(), StorageConfig::default()),
        Err(StorageError::DirectoryBusy)
    ));
    drop(inspector);
    assert_eq!(fs::read(&mark).unwrap(), before);

    OpenOptions::new()
        .write(true)
        .open(directory.path().join("0-65536.rec"))
        .unwrap()
        .write_all_at(&99i32.to_le_bytes(), 16)
        .unwrap();
    let inspector = ArchiveInspection::open(directory.path()).unwrap();
    assert!(inspector.verify_recording(id).is_err());
}

#[test]
fn a_bad_detached_file_does_not_publish_a_new_start() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    archive.detach_segments(id, 65_536).unwrap();
    OpenOptions::new()
        .write(true)
        .open(directory.path().join("0-0.rec"))
        .unwrap()
        .write_all_at(&999i32.to_le_bytes(), 65_472 + 16)
        .unwrap();
    assert!(matches!(
        archive.attach_segments(id),
        Err(StorageError::Corrupt { .. })
    ));
    assert_eq!(
        archive
            .recording(id)
            .unwrap()
            .unwrap()
            .stream
            .start_position,
        65_536
    );
    assert_eq!(archive.delete_detached_segments(id).unwrap(), 1);
    assert_eq!(archive.verify_recording(id).unwrap().frames, 2);
    archive.close().unwrap();
}

#[test]
fn retry_finishes_tail_cleanup_after_the_smaller_stop_was_committed() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    archive.close().unwrap();

    // Simulate interruption just after the catalog write and before erasing
    // the suffix of the final segment. The first entry starts at offset 32.
    OpenOptions::new()
        .write(true)
        .open(directory.path().join("archive.catalog"))
        .unwrap()
        .write_all_at(&65_600i64.to_le_bytes(), 32 + 32 + 48)
        .unwrap();
    let tail_path = directory.path().join("0-65536.rec");
    assert_eq!(&fs::read(&tail_path).unwrap()[96..100], b"data");
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert_eq!(archive.verify_recording(id).unwrap().frames, 2);
    assert_eq!(archive.truncate_recording(id, 65_600).unwrap(), 0);
    assert!(
        fs::read(&tail_path).unwrap()[64..]
            .iter()
            .all(|&byte| byte == 0)
    );
    archive.close().unwrap();
}

#[test]
fn recovery_refuses_to_publish_a_stop_across_a_missing_segment() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(65_472)).unwrap();
    archive.append(id, &frame(65_472, 1, 36)).unwrap();
    archive.append(id, &frame(65_536, 1, 36)).unwrap();
    drop(archive);
    fs::remove_file(directory.path().join("0-0.rec")).unwrap();
    assert!(matches!(
        ArchiveStorage::open(directory.path(), StorageConfig::default()),
        Err(StorageError::Corrupt {
            reason: "visible segments are not contiguous",
            ..
        })
    ));
    let inspector = aerolith_archive::storage::ArchiveInspection::open(directory.path()).unwrap();
    assert_eq!(
        inspector
            .recordings()
            .next()
            .unwrap()
            .unwrap()
            .stop_position,
        None
    );
}

#[test]
fn purge_retries_unlinked_files_after_the_tombstone_was_committed() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    archive.close().unwrap();

    // Simulate a committed DELETED state with two files left on disk.
    OpenOptions::new()
        .write(true)
        .open(directory.path().join("archive.catalog"))
        .unwrap()
        .write_all_at(&2i32.to_le_bytes(), 32 + 4)
        .unwrap();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert!(archive.recording(id).unwrap().is_none());
    assert!(matches!(
        archive.reader(id),
        Err(StorageError::UnknownRecording(_))
    ));
    assert_eq!(archive.purge_recording(id).unwrap(), 2);
    assert_eq!(archive.purge_recording(id).unwrap(), 0);
    assert!(!directory.path().join("0-65536.rec").exists());
    archive.close().unwrap();
}

fn migration_fixture(archive: &mut ArchiveStorage) -> (RecordingId, RecordingId) {
    let prefix = archive.start_recording(stream(65_472)).unwrap();
    archive.append(prefix, &frame(65_472, 1, 36)).unwrap();
    assert_eq!(archive.stop_recording(prefix).unwrap(), 65_536);
    let suffix = archive.start_recording(stream(65_536)).unwrap();
    archive.append(suffix, &frame(65_536, 1, 36)).unwrap();
    assert_eq!(archive.stop_recording(suffix).unwrap(), 65_600);
    (prefix, suffix)
}

#[test]
fn migration_publishes_both_ranges_and_reopens_without_staged_links() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let (prefix, suffix) = migration_fixture(&mut archive);
    assert_eq!(archive.migrate_segments(prefix, suffix).unwrap(), 1);
    assert_eq!(archive.migrate_segments(prefix, suffix).unwrap(), 0);
    assert_eq!(archive.verify_recording(prefix).unwrap().frames, 0);
    assert_eq!(archive.verify_recording(suffix).unwrap().frames, 2);
    assert_eq!(
        archive
            .recording(suffix)
            .unwrap()
            .unwrap()
            .stream
            .start_position,
        65_472
    );
    assert!(!directory.path().join("0-0.rec").exists());
    assert!(!directory.path().join("0-65536.rec").exists());
    assert!(directory.path().join("1-0.rec").is_file());
    archive.close().unwrap();

    let archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert_eq!(
        archive.verify_recording(suffix).unwrap().stop_position,
        65_600
    );
    archive.close().unwrap();
}

#[test]
fn restart_resolves_migration_links_on_either_side_of_publication() {
    for committed in [false, true] {
        let directory = Directory::new();
        let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
        let (prefix, suffix) = migration_fixture(&mut archive);
        archive.close().unwrap();

        let stage = directory.path().join(".aerolith-segment-stage");
        fs::create_dir(&stage).unwrap();
        let src = directory.path().join("0-0.rec");
        fs::hard_link(&src, stage.join("0-0.rec")).unwrap();
        fs::hard_link(&src, stage.join("1-0.rec")).unwrap();
        fs::hard_link(&src, directory.path().join("1-0.rec")).unwrap();
        fs::hard_link(
            directory.path().join("0-65536.rec"),
            stage.join("0-65536.rec"),
        )
        .unwrap();
        if committed {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(directory.path().join("archive.catalog"))
                .unwrap();
            let mut length = [0; 4];
            file.read_exact_at(&mut length, 32).unwrap();
            let second = 32 + (32 + u64::from(u32::from_le_bytes(length))).next_multiple_of(64);
            file.write_all_at(&65_472i64.to_le_bytes(), 32 + 32 + 48)
                .unwrap();
            file.write_all_at(&65_472i64.to_le_bytes(), second + 32 + 40)
                .unwrap();
        }

        let archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
        assert!(!stage.exists());
        assert_eq!(src.exists(), !committed);
        assert_eq!(directory.path().join("1-0.rec").exists(), committed);
        assert_eq!(
            archive.verify_recording(prefix).unwrap().frames,
            u64::from(!committed)
        );
        assert_eq!(
            archive.verify_recording(suffix).unwrap().frames,
            1 + u64::from(committed)
        );
        archive.close().unwrap();
    }
}

#[test]
fn checksums_cover_catalog_bodies_and_aligned_payloads_and_allow_explicit_repair() {
    use aerolith_archive::storage::{ArchiveInspection, Checksum};

    for checksum in [Checksum::Crc32, Checksum::Crc32c] {
        let directory = Directory::new();
        let config = StorageConfig {
            checksum: Some(checksum),
            ..StorageConfig::default()
        };
        let mut archive = ArchiveStorage::open(directory.path(), config.clone()).unwrap();
        let id = history_fixture(&mut archive);
        archive.truncate_recording(id, 65_600).unwrap();
        let mut image = stream(65_600);
        image.session_id = 99;
        let mut new_frame = frame(65_600, 1, 36);
        new_frame[12..16].copy_from_slice(&99i32.to_le_bytes());
        archive.extend_recording(id, &image).unwrap();
        archive.append(id, &new_frame).unwrap();
        archive.stop_recording(id).unwrap();
        archive
            .update_recording_channel(id, "aeron:ipc", "aeron:ipc?alias=rewritten")
            .unwrap();
        assert_eq!(archive.verify_recording(id).unwrap().frames, 3);
        assert_eq!(
            archive.recording(id).unwrap().unwrap().stream.session_id,
            99
        );
        archive.close().unwrap();
        assert!(ArchiveInspection::open(directory.path()).is_err());

        OpenOptions::new()
            .write(true)
            .open(directory.path().join("0-65536.rec"))
            .unwrap()
            .write_all_at(b"X", 96)
            .unwrap();
        let inspector =
            ArchiveInspection::open_with_checksum(directory.path(), Some(checksum)).unwrap();
        assert!(matches!(
            inspector.verify_recording(id),
            Err(StorageError::Corrupt { .. })
        ));
        drop(inspector);
        let mut archive = ArchiveStorage::open(directory.path(), config).unwrap();
        archive.repair_recording_tail(id, 65_600).unwrap();
        assert_eq!(archive.verify_recording(id).unwrap().frames, 2);
        archive.close().unwrap();
    }
}

#[test]
fn checksummed_unfinished_repair_requires_opt_in_and_a_zero_suffix() {
    use aerolith_archive::storage::Checksum;
    let directory = Directory::new();
    let mut config = StorageConfig {
        checksum: Some(Checksum::Crc32c),
        ..StorageConfig::default()
    };
    let mut archive = ArchiveStorage::open(directory.path(), config.clone()).unwrap();
    let id = archive.start_recording(stream(0)).unwrap();
    archive.append(id, &frame(0, 1, 36)).unwrap();
    archive.append(id, &frame(64, 1, 36)).unwrap();
    drop(archive);
    let file = OpenOptions::new()
        .write(true)
        .open(directory.path().join("0-0.rec"))
        .unwrap();
    file.write_all_at(b"X", 96).unwrap();
    assert!(matches!(
        ArchiveStorage::open(directory.path(), config.clone()),
        Err(StorageError::Corrupt { .. })
    ));
    config.repair_incomplete_checksum_tail = true;
    file.write_all_at(b"Y", 128).unwrap();
    assert!(matches!(
        ArchiveStorage::open(directory.path(), config.clone()),
        Err(StorageError::Corrupt { .. })
    ));
    file.write_all_at(&[0], 128).unwrap();
    let archive = ArchiveStorage::open(directory.path(), config).unwrap();
    assert_eq!(archive.verify_recording(id).unwrap().stop_position, 64);
    archive.close().unwrap();
    assert!(
        fs::read(directory.path().join("0-0.rec")).unwrap()[64..]
            .iter()
            .all(|&byte| byte == 0)
    );
}

#[test]
fn a_growing_channel_rewrite_preserves_neighboring_descriptors_and_reserved_ids() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let first = history_fixture(&mut archive);
    let deleted = archive.start_recording(stream(0)).unwrap();
    archive.stop_recording(deleted).unwrap();
    archive.purge_recording(deleted).unwrap();
    let last = archive.start_recording(stream(0)).unwrap();
    archive.stop_recording(last).unwrap();

    let channel = format!("aeron:ipc?alias={}", "x".repeat(4096));
    archive
        .update_recording_channel(first, &channel, &channel)
        .unwrap();
    assert_eq!(archive.recording(last).unwrap().unwrap().stream, stream(0));
    archive.close().unwrap();

    let mut reopened = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert_eq!(
        reopened
            .recording(first)
            .unwrap()
            .unwrap()
            .stream
            .original_channel,
        channel
    );
    assert_eq!(reopened.purge_recording(deleted).unwrap(), 0);
    assert_eq!(reopened.start_recording(stream(0)).unwrap(), RecordingId(3));
    reopened.close().unwrap();
}

#[test]
fn migration_appends_at_a_segment_boundary_and_refuses_a_conflicting_path() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let (prefix, suffix) = migration_fixture(&mut archive);
    let conflict = directory.path().join("0-65536.rec");
    assert!(matches!(
        archive.migrate_segments(suffix, prefix),
        Err(StorageError::InvalidRecording(_))
    ));
    assert_eq!(archive.verify_recording(suffix).unwrap().frames, 1);
    assert_eq!(archive.verify_recording(prefix).unwrap().frames, 1);
    fs::remove_file(conflict).unwrap();

    assert_eq!(archive.migrate_segments(suffix, prefix).unwrap(), 1);
    assert_eq!(archive.verify_recording(prefix).unwrap().frames, 2);
    assert_eq!(archive.verify_recording(suffix).unwrap().frames, 0);
    archive.close().unwrap();
}

#[test]
fn committed_prefix_purge_restarts_without_removing_earlier_detached_history() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(0)).unwrap();
    archive.append(id, &frame(0, 0, 65_536)[..32]).unwrap();
    archive.append(id, &frame(65_536, 0, 65_536)[..32]).unwrap();
    archive.append(id, &frame(131_072, 1, 36)).unwrap();
    archive.stop_recording(id).unwrap();
    archive.detach_segments(id, 65_536).unwrap();
    archive.close().unwrap();

    let stage = directory.path().join(".aerolith-segment-stage");
    fs::create_dir(&stage).unwrap();
    let to_purge = directory.path().join("0-65536.rec");
    fs::hard_link(&to_purge, stage.join("0-65536.rec")).unwrap();
    OpenOptions::new()
        .write(true)
        .open(directory.path().join("archive.catalog"))
        .unwrap()
        .write_all_at(&131_072i64.to_le_bytes(), 32 + 32 + 40)
        .unwrap();

    let archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert!(!stage.exists());
    assert!(!to_purge.exists());
    assert!(directory.path().join("0-0.rec").exists());
    assert_eq!(archive.verify_recording(id).unwrap().frames, 1);
    archive.close().unwrap();
}

#[test]
fn an_uncommitted_whole_purge_preserves_detached_history_on_restart() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = history_fixture(&mut archive);
    archive.detach_segments(id, 65_536).unwrap();
    archive.close().unwrap();

    let stage = directory.path().join(".aerolith-purge-stage");
    fs::create_dir(&stage).unwrap();
    let detached = directory.path().join("0-0.rec");
    fs::hard_link(&detached, stage.join("0-0.rec")).unwrap();

    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    assert!(!stage.exists());
    assert!(detached.exists());
    assert_eq!(archive.attach_segments(id).unwrap(), 1);
    assert_eq!(archive.verify_recording(id).unwrap().frames, 3);
    archive.close().unwrap();
}

#[test]
fn embedded_events_preserve_payloads_through_padding_and_reopen() {
    let directory = Directory::new();
    let config = StorageConfig {
        checksum: Some(aerolith_archive::storage::Checksum::Crc32c),
        ..StorageConfig::default()
    };
    let mut archive = ArchiveStorage::open(directory.path(), config.clone()).unwrap();
    let spec = RecordingSpec {
        start_position: 65_504,
        initial_term_id: i32::MAX,
        ..RecordingSpec::embedded(44)
    };
    let id = archive.start_recording(spec).unwrap();

    assert!(matches!(
        archive.append_event(id, &[0; 993]),
        Err(StorageError::InvalidRecording(_))
    ));
    assert_eq!(archive.recording_position(id), Some(65_504));
    assert_eq!(archive.append_event(id, b"tick\0").unwrap(), 65_600);
    assert_eq!(archive.append_event(id, b"").unwrap(), 65_632);
    assert_eq!(archive.stop_recording(id).unwrap(), 65_632);
    archive.close().unwrap();

    let archive = ArchiveStorage::open(directory.path(), config).unwrap();
    let mut frames = archive.reader(id).unwrap();
    let mut scratch = [0; 64];
    let padding = frames.next(&mut scratch).unwrap().unwrap();
    assert_eq!(
        padding.header.kind,
        aerolith_codec::frame::FrameKind::Padding
    );
    let data = frames.next(&mut scratch).unwrap().unwrap();
    assert_eq!(data.header.term_id, i32::MIN);

    let mut events = archive.event_reader(id).unwrap();
    assert_eq!(events.next_event().unwrap(), Some(b"tick\0".as_slice()));
    assert_eq!(events.next_event().unwrap(), Some(b"".as_slice()));
    assert_eq!(events.next_event().unwrap(), None);
    assert_eq!(events.position(), 65_632);
}

#[test]
fn embedded_event_reader_rejects_fragmented_frames_without_consuming_them() {
    let directory = Directory::new();
    let mut archive = ArchiveStorage::open(directory.path(), StorageConfig::default()).unwrap();
    let id = archive.start_recording(stream(0)).unwrap();
    let mut fragment = frame(0, 1, 36);
    fragment[5] = 0x80;
    archive.append(id, &fragment).unwrap();
    archive.stop_recording(id).unwrap();

    let mut reader = archive.event_reader(id).unwrap();
    assert!(matches!(
        reader.next_event(),
        Err(StorageError::Unsupported("fragmented event payload"))
    ));
    assert_eq!(reader.position(), 0);
}
