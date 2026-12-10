//! Fixture writer and reader for the pinned Java Archive interop test.

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{self, Read};
    use std::path::PathBuf;

    use aerolith_archive::storage::{ArchiveStorage, RecordingId, RecordingSpec, StorageConfig};

    let mut args = std::env::args().skip(1);
    let action = args.next().ok_or("missing action")?;
    let directory = PathBuf::from(args.next().ok_or("missing directory")?);
    let mut archive = ArchiveStorage::open(&directory, StorageConfig::default())?;

    match action.as_str() {
        "write" | "hold" => {
            let expected: i64 = args.next().ok_or("missing recording ID")?.parse()?;
            let id = archive.start_recording(RecordingSpec {
                start_position: 0,
                initial_term_id: 15,
                segment_length: 65_536,
                term_length: 65_536,
                mtu_length: 1024,
                session_id: 33,
                stream_id: 44,
                stripped_channel: "aeron:ipc".into(),
                original_channel: "aeron:ipc?term-length=64k|mtu=1024".into(),
                source_identity: "aeron:ipc".into(),
            })?;
            assert_eq!(id, RecordingId(expected));
            let mut frame = [0; 64];
            frame[..4].copy_from_slice(&36i32.to_le_bytes());
            frame[5..8].copy_from_slice(&[0xc0, 1, 0]);
            frame[12..16].copy_from_slice(&33i32.to_le_bytes());
            frame[16..20].copy_from_slice(&44i32.to_le_bytes());
            frame[20..24].copy_from_slice(&15i32.to_le_bytes());
            frame[24..32].copy_from_slice(&777i64.to_le_bytes());
            frame[32..36].copy_from_slice(b"rust");
            assert_eq!(archive.append(id, &frame)?, 64);
            if action == "hold" {
                println!("READY {}", id.0);
                let _ = io::stdin().read(&mut [0; 1])?;
            } else {
                assert_eq!(archive.stop_recording(id)?, 64);
            }
        }
        "read" => {
            let id = RecordingId(args.next().ok_or("missing recording ID")?.parse()?);
            let payload = args.next().ok_or("missing expected payload")?;
            let descriptor = archive.recording(id)?.ok_or("missing recording")?;
            assert_eq!(descriptor.stop_position, Some(64));
            assert_eq!(descriptor.stream.stream_id, 44);
            assert_eq!(descriptor.stream.term_length, 65_536);
            let mut reader = archive.reader(id)?;
            let mut buffer = [0; 64];
            let frame = reader.next(&mut buffer)?.ok_or("missing recording frame")?;
            assert_eq!(&frame.bytes[32..36], payload.as_bytes());
            assert_eq!(reader.position(), 64);
            assert!(reader.next(&mut buffer)?.is_none());
        }
        "history-edit" => {
            let operation = args.next().ok_or("missing operation")?;
            let id = RecordingId(args.next().ok_or("missing recording ID")?.parse()?);
            match operation.as_str() {
                "detach" => {
                    let position = args.next().ok_or("missing position")?.parse()?;
                    archive.detach_segments(id, position)?;
                }
                "attach" => println!("{}", archive.attach_segments(id)?),
                "purge" => println!("{}", archive.purge_recording(id)?),
                _ => return Err("unknown history operation".into()),
            }
        }
        _ => return Err("unknown action".into()),
    }

    archive.close()?;
    Ok(())
}

#[cfg(not(unix))]
fn main() {
    panic!("storage handoff requires Unix positional file I/O");
}
