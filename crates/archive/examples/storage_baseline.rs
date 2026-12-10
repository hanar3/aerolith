//! Single-frame storage microbenchmark. The caller provides a fresh directory.

#[cfg(unix)]
mod baseline {
    use std::error::Error;
    use std::time::Instant;

    use aerolith_archive::storage::{ArchiveStorage, RecordingSpec, StorageConfig, SyncLevel};

    const TERM: usize = 65_536;

    pub fn run() -> Result<(), Box<dyn Error>> {
        let mut args = std::env::args().skip(1);
        let directory = args.next().ok_or("expected a fresh archive directory")?;
        let payload: usize = args.next().ok_or("expected payload bytes")?.parse()?;
        let messages: usize = args.next().ok_or("expected message count")?.parse()?;
        let sync = match args.next().as_deref() {
            Some("none") => SyncLevel::None,
            Some("data") => SyncLevel::Data,
            _ => return Err("expected sync mode none or data".into()),
        };
        if !(1..=4096).contains(&payload) || !(1..=1_000_000).contains(&messages) {
            return Err("payload must be 1–4096 bytes and count must be 1–1000000".into());
        }

        std::fs::create_dir(&directory)?;
        let mut archive = ArchiveStorage::open(
            directory,
            StorageConfig {
                catalog_sync: sync,
                segment_sync: sync,
                ..StorageConfig::default()
            },
        )?;
        let id = archive.start_recording(RecordingSpec {
            start_position: 0,
            initial_term_id: 15,
            segment_length: (16 * TERM) as u32,
            term_length: TERM as u32,
            mtu_length: 8192,
            session_id: 33,
            stream_id: 44,
            stripped_channel: "aeron:ipc".into(),
            original_channel: "aeron:ipc?term-length=64k|mtu=8192".into(),
            source_identity: "aeron:ipc".into(),
        })?;
        let frame_len = 32 + payload;
        let aligned = frame_len.next_multiple_of(32);
        let mut frame = vec![0; aligned];
        frame[32..frame_len].fill(0x5a);
        let mut samples = Vec::with_capacity(messages);
        let mut position = 0;
        let start = Instant::now();
        for sequence in 0..messages {
            let remaining = TERM - position % TERM;
            if remaining < aligned {
                let mut padding = [0; 32];
                header(&mut padding, position, remaining, 0);
                let next = archive.append(id, &padding)?;
                position += remaining;
                assert_eq!(next, position as i64);
            }
            header(&mut frame, position, frame_len, 1);
            frame[24..32].copy_from_slice(&(sequence as u64).to_le_bytes());
            let before = Instant::now();
            let next = archive.append(id, &frame)?;
            samples.push(before.elapsed().as_nanos());
            position += aligned;
            assert_eq!(next, position as i64);
        }
        let elapsed = start.elapsed();
        assert_eq!(archive.stop_recording(id)?, position as i64);

        let mut reader = archive.reader(id)?;
        let mut buffer = vec![0; aligned];
        let mut seen = 0;
        while let Some(stored) = reader.next(&mut buffer)? {
            if stored.bytes[6] == 1 {
                let sequence = u64::from_le_bytes(stored.bytes[24..32].try_into()?);
                assert_eq!(sequence, seen);
                assert!(stored.bytes[32..frame_len].iter().all(|&byte| byte == 0x5a));
                seen += 1;
            }
        }
        assert_eq!(seen, messages as u64);
        assert_eq!(reader.position(), position as i64);
        archive.close()?;

        samples.sort_unstable();
        let percentile = |permille: usize| samples[(samples.len() * permille).div_ceil(1000) - 1];
        println!(
            "payload_bytes,messages,logical_frame_bytes,sync,elapsed_ns,messages_per_sec,payload_bytes_per_sec,p50_append_ns,p95_append_ns,p99_append_ns,p999_append_ns"
        );
        let rate = messages as f64 / elapsed.as_secs_f64();
        println!(
            "{payload},{messages},{position},{sync:?},{},{rate:.0},{:.0},{},{},{},{}",
            elapsed.as_nanos(),
            rate * payload as f64,
            percentile(500),
            percentile(950),
            percentile(990),
            percentile(999)
        );
        Ok(())
    }

    fn header(frame: &mut [u8], position: usize, length: usize, kind: u16) {
        frame[..4].copy_from_slice(&(length as u32).to_le_bytes());
        frame[5] = 0xc0;
        frame[6..8].copy_from_slice(&kind.to_le_bytes());
        frame[8..12].copy_from_slice(&((position % TERM) as u32).to_le_bytes());
        frame[12..16].copy_from_slice(&33i32.to_le_bytes());
        frame[16..20].copy_from_slice(&44i32.to_le_bytes());
        frame[20..24].copy_from_slice(&(15 + (position / TERM) as i32).to_le_bytes());
    }
}

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    baseline::run()
}

#[cfg(not(unix))]
fn main() {
    panic!("storage baseline requires Unix positional file I/O");
}
