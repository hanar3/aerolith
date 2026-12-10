//! Read-only inspection and explicit recovery for modern archive directories.

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use aerolith_archive::storage::{
        ArchiveInspection, ArchiveStorage, RecordingId, StorageConfig, SyncLevel,
    };

    let usage = "usage: aerolith-archive-tool <list|verify|recover> <directory> [recording-id]";
    let mut args = std::env::args().skip(1);
    let command = args.next().ok_or(usage)?;
    let directory = args.next().ok_or(usage)?;
    let id = args.next();
    if args.next().is_some() {
        return Err(usage.into());
    }
    match (command.as_str(), id) {
        ("list", None) => {
            for entry in ArchiveInspection::open(directory)?.recordings() {
                let entry = entry?;
                println!(
                    "{}\t{}\t{}\t{}\t{}",
                    entry.id.0,
                    entry.stream.stream_id,
                    entry.stream.start_position,
                    entry
                        .stop_position
                        .map_or_else(|| "unfinished".to_owned(), |position| position.to_string()),
                    entry.stream.original_channel
                );
            }
        }
        ("verify", Some(id)) => {
            let result =
                ArchiveInspection::open(directory)?.verify_recording(RecordingId(id.parse()?))?;
            println!(
                "{} frames through position {}",
                result.frames, result.stop_position
            );
        }
        ("recover", None) => {
            // Require an existing offline archive before entering mutable recovery.
            drop(ArchiveInspection::open(&directory)?);
            let config = StorageConfig {
                catalog_sync: SyncLevel::DataAndMetadata,
                segment_sync: SyncLevel::DataAndMetadata,
                ..StorageConfig::default()
            };
            ArchiveStorage::open(directory, config)?.close()?;
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}

#[cfg(not(unix))]
fn main() {
    eprintln!("aerolith-archive-tool requires Unix positional file I/O");
    std::process::exit(1);
}
