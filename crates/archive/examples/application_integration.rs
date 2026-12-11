//! Record an existing application's inputs and replay them through its handler.
//! Aerolith frames event payloads in-process without a Media Driver or IPC.
//!
//! Run with a fresh directory:
//! cargo run -p aerolith-archive --example application_integration -- /tmp/my-archive

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use aerolith_archive::storage::{ArchiveStorage, RecordingSpec, StorageConfig};

    let directory = std::env::args()
        .nth(1)
        .ok_or("expected a fresh archive directory")?;
    std::fs::create_dir(&directory)?;
    let mut archive = ArchiveStorage::open(directory, StorageConfig::default())?;
    let recording = archive.start_recording(RecordingSpec {
        start_position: 0,
        initial_term_id: 15,
        term_length: 65_536,
        segment_length: 65_536,
        mtu_length: 1024,
        session_id: 33,
        stream_id: 44,
        stripped_channel: "aeron:ipc".into(),
        original_channel: "aeron:ipc?term-length=64k|mtu=1024".into(),
        source_identity: "example-input".into(),
    })?;

    let mut live_total = 0;
    for event in [3_i64, -2, 5] {
        // Record at the input boundary, then call the existing application handler.
        archive.append_event(recording, &event.to_le_bytes())?;
        handle_input(&mut live_total, event);
    }
    let stop = archive.stop_recording(recording)?;

    let mut replayed_total = 0;
    let mut reader = archive.event_reader(recording)?;
    while let Some(payload) = reader.next_event()? {
        let event = i64::from_le_bytes(payload.try_into()?);
        handle_input(&mut replayed_total, event);
    }
    assert_eq!(reader.position(), stop);
    assert_eq!(replayed_total, live_total);
    println!(
        "Recording {}: live total {live_total}, replayed total {replayed_total}",
        recording.0
    );
    archive.close()?;
    Ok(())
}

#[cfg(unix)]
fn handle_input(total: &mut i64, event: i64) {
    *total += event;
}

#[cfg(not(unix))]
fn main() {
    panic!("the storage example requires Unix positional file I/O");
}
