//! Standalone recording service for the pinned native-client experiment.
#![forbid(unsafe_code)]

mod adapter;

use std::io::{self, Read};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use aerolith_archive::recording::{RecordingArchive, RecordingConfig};
use aerolith_archive::storage::{ArchiveStorage, StorageConfig, SyncLevel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let directory = args.next().ok_or("missing driver directory")?;
    let archive = args.next().ok_or("missing archive directory")?;
    let control = args
        .next()
        .unwrap_or_else(|| "aeron:ipc?term-length=64k".into());
    let adapter = adapter::NativeTransport::connect(directory.clone())?;
    let archive_id = adapter.archive_id();
    let storage = ArchiveStorage::open(
        archive,
        StorageConfig {
            archive_id,
            aeron_directory: directory,
            catalog_sync: SyncLevel::Data,
            segment_sync: SyncLevel::Data,
            ..StorageConfig::default()
        },
    )?;
    let mut server = RecordingArchive::new(
        adapter,
        storage,
        RecordingConfig {
            control_channel: control,
            segment_length: 65_536,
            ..RecordingConfig::default()
        },
    )?;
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
