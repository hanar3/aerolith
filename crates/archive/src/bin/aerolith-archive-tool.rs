//! Read-only inspection and explicit recovery for modern archive directories.

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use aerolith_archive::storage::{
        ArchiveInspection, ArchiveStorage, Checksum, RecordingId, StorageConfig, SyncLevel,
    };

    let usage = "usage: aerolith-archive-tool [--checksum crc32|crc32c] COMMAND DIRECTORY [ARGS]\n\
        commands: list, verify RECORDING_ID, recover, repair-unfinished,\n\
        repair-tail RECORDING_ID POSITION, upgrade-v2 DESTINATION";
    let mut args = std::env::args().skip(1).peekable();
    let checksum = if args.peek().is_some_and(|arg| arg == "--checksum") {
        args.next();
        Some(match args.next().as_deref() {
            Some("crc32") => Checksum::Crc32,
            Some("crc32c") => Checksum::Crc32c,
            _ => return Err(usage.into()),
        })
    } else {
        None
    };
    let command = args.next().ok_or(usage)?;
    let directory = args.next().ok_or(usage)?;
    let first = args.next();
    let second = args.next();
    if args.next().is_some() {
        return Err(usage.into());
    }
    match (command.as_str(), first, second) {
        ("list", None, None) => {
            for entry in ArchiveInspection::open_with_checksum(directory, checksum)?.recordings() {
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
        ("verify", Some(id), None) => {
            let result = ArchiveInspection::open_with_checksum(directory, checksum)?
                .verify_recording(RecordingId(id.parse()?))?;
            println!(
                "{} frames through position {}",
                result.frames, result.stop_position
            );
        }
        ("recover" | "repair-unfinished", None, None) => {
            // Require an existing offline archive before entering mutable recovery.
            drop(ArchiveInspection::open_with_checksum(&directory, checksum)?);
            let config = StorageConfig {
                catalog_sync: SyncLevel::DataAndMetadata,
                segment_sync: SyncLevel::DataAndMetadata,
                checksum,
                repair_incomplete_checksum_tail: command == "repair-unfinished",
                ..StorageConfig::default()
            };
            ArchiveStorage::open(directory, config)?.close()?;
        }
        ("repair-tail", Some(id), Some(position)) => {
            drop(ArchiveInspection::open_with_checksum(&directory, checksum)?);
            let mut archive = ArchiveStorage::open(
                directory,
                StorageConfig {
                    catalog_sync: SyncLevel::DataAndMetadata,
                    segment_sync: SyncLevel::DataAndMetadata,
                    checksum,
                    ..StorageConfig::default()
                },
            )?;
            archive.repair_recording_tail(RecordingId(id.parse()?), position.parse()?)?;
            archive.close()?;
        }
        ("upgrade-v2", Some(destination), None) if checksum.is_none() => {
            ArchiveStorage::upgrade_v2(directory, destination)?;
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
