//! Standalone recording service for the pinned native-client experiment.
#![forbid(unsafe_code)]

mod adapter;
mod client_check;
mod security_check;
mod subscription_check;

use std::io::{self, Read};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use aerolith_archive::recording::{RecordingArchive, RecordingConfig};
use aerolith_archive::storage::{ArchiveStorage, Checksum, StorageConfig, SyncLevel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let directory = args.next().ok_or("missing driver directory")?;
    if directory == "--client-check" {
        let driver = args.next().ok_or("missing driver directory")?;
        return client_check::run(
            &driver,
            args.next().as_deref() == Some("--expect-challenge"),
        );
    }
    if directory == "--subscription-check" {
        return subscription_check::run(args);
    }
    let archive = args.next().ok_or("missing archive directory")?;
    let control = args
        .next()
        .unwrap_or_else(|| "aeron:ipc?term-length=64k".into());
    let adapter = adapter::NativeTransport::connect(directory.clone())?;
    let archive_id = adapter.archive_id();
    let checksum = match std::env::var("AEROLITH_CHECKSUM").as_deref() {
        Ok("crc32") => Some(Checksum::Crc32),
        Ok("crc32c") => Some(Checksum::Crc32c),
        Err(std::env::VarError::NotPresent) => None,
        _ => return Err("AEROLITH_CHECKSUM must be crc32 or crc32c".into()),
    };
    let sync = match std::env::var("AEROLITH_SYNC").as_deref() {
        Ok("none") => SyncLevel::None,
        Ok("data") | Err(std::env::VarError::NotPresent) => SyncLevel::Data,
        _ => return Err("AEROLITH_SYNC must be none or data".into()),
    };
    let storage = ArchiveStorage::open(
        archive,
        StorageConfig {
            archive_id,
            aeron_directory: directory,
            catalog_sync: sync,
            segment_sync: sync,
            checksum,
            ..StorageConfig::default()
        },
    )?;
    let config = RecordingConfig {
        control_channel: control,
        control_stream_id: std::env::var("AEROLITH_CONTROL_STREAM")
            .map_or(Ok(10), |value| value.parse())?,
        segment_length: std::env::var("AEROLITH_SEGMENT_LENGTH")
            .map_or(Ok(65_536), |value| value.parse())?,
        ..RecordingConfig::default()
    };
    let mut server = match args.next().as_deref() {
        Some("--interop-security") => RecordingArchive::with_security(
            adapter,
            storage,
            config,
            security_check::ChallengeFixture,
        )?,
        None => RecordingArchive::new(adapter, storage, config)?,
        Some(_) => return Err("unknown server option".into()),
    };
    let (shutdown, requested) = mpsc::channel();
    thread::spawn(move || {
        let result = io::stdin().read(&mut [0; 1]);
        let _ = shutdown.send(result);
    });
    println!("READY");
    while let Err(mpsc::TryRecvError::Empty) = requested.try_recv() {
        if server.do_work()? == 0 {
            thread::sleep(Duration::from_micros(50));
        }
    }
    server.shutdown()?;
    Ok(())
}
