//! Exercises the Archive data subscriber against the pinned Java service.

use std::error::Error;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use aerolith_archive::client::{
    ArchiveClient, ClientConfig, ClientError, MergeDestinations, PersistentConfig,
    PersistentSubscription, ReplayMerge, ReplayMergeConfig, SubscriptionPoll,
};
use aerolith_archive::storage::RecordingId;
use aerolith_codec::frame::split_frame;

use crate::adapter::NativeTransport;

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let driver = args.next().ok_or("driver directory")?;
    let mode = args.next().ok_or("subscription mode")?;
    let recording = RecordingId(args.next().ok_or("recording id")?.parse()?);
    let stream = args.next().ok_or("stream id")?.parse()?;
    let position = args.next().ok_or("start position")?.parse()?;
    let timeout = Duration::from_secs(5);
    let connect = || {
        ArchiveClient::connect(
            NativeTransport::connect(driver.clone())?,
            (),
            ClientConfig {
                request_channel: "aeron:ipc".into(),
                request_stream: 11,
                response_channel: "aeron:ipc".into(),
                response_stream: 31,
                timeout,
            },
        )
    };
    match mode.as_str() {
        "merge" => {
            let mut delivery = ReplayMerge::new(
                connect()?,
                ReplayMergeConfig {
                    recording,
                    position,
                    stream,
                    session: args.next().ok_or("live session")?.parse()?,
                    destinations: MergeDestinations {
                        replay_destination: args.next().ok_or("replay destination")?,
                        live_destination: args.next().ok_or("live destination")?,
                    },
                    timeout,
                },
            )?;
            let end: i64 = args.next().ok_or("live stop position")?.parse()?;
            let mut expected = position;
            let mut merged = false;
            until(|| {
                let status = delivery.poll(|position, block| {
                    check_frames(&mut expected, position, block);
                    true
                })?;
                if status == SubscriptionPoll::Merged {
                    merged = true;
                    println!("MERGED {expected}");
                    io::stdout().flush()?;
                }
                Ok(merged && delivery.position() == end)
            })?;
        }
        "persistent-live" => {
            let replay_destination = args.next().ok_or("replay destination")?;
            let live_destination = args.next().ok_or("live destination")?;
            let end: i64 = args.next().ok_or("expected end position")?.parse()?;
            let mut delivery = PersistentSubscription::new(
                PersistentConfig {
                    recording,
                    position,
                    stream,
                    replay_channel: "aeron:ipc".into(),
                    merge: Some(MergeDestinations {
                        replay_destination,
                        live_destination,
                    }),
                    timeout,
                    retry_delay: Duration::from_millis(20),
                },
                connect,
            )?;
            let mut expected = position;
            let mut merges = 0;
            let mut disconnected = false;
            until(|| {
                let status = delivery.poll(|position, block| {
                    check_frames(&mut expected, position, block);
                    true
                })?;
                assert_eq!(expected, delivery.position(), "persistent live cursor");
                if status == SubscriptionPoll::Merged {
                    merges += 1;
                    println!("MERGED {expected}");
                    io::stdout().flush()?;
                }
                if status == SubscriptionPoll::Reconnecting && !disconnected {
                    println!("RECONNECTING {expected}");
                    io::stdout().flush()?;
                    disconnected = true;
                }
                Ok(disconnected && merges == 2 && expected == end)
            })?;
        }
        "persistent" => {
            let end: i64 = args.next().ok_or("expected end position")?.parse()?;
            let mut attempts = 0;
            let mut delivery = PersistentSubscription::new(
                PersistentConfig {
                    recording,
                    position,
                    stream,
                    replay_channel: "aeron:ipc".into(),
                    merge: None,
                    timeout,
                    retry_delay: Duration::from_millis(20),
                },
                || {
                    attempts += 1;
                    if attempts == 1 {
                        Err(ClientError::Disconnected)
                    } else {
                        connect()
                    }
                },
            )?;
            let mut expected = position;
            let mut last_rejected = None;
            let mut reconnect = false;
            until(|| {
                let status = delivery.poll(|position, block| {
                    if last_rejected.is_none() {
                        last_rejected = Some(position);
                        return false;
                    }
                    check_frames(&mut expected, position, block);
                    true
                })?;
                if status == SubscriptionPoll::Reconnecting {
                    reconnect = true;
                }
                if status == SubscriptionPoll::Exhausted {
                    assert_eq!(Some(position), last_rejected, "first block rejected");
                    assert_eq!(end, delivery.position(), "exhausted at stop position");
                    assert_eq!(end, expected, "no gaps or duplicates");
                    assert!(
                        reconnect,
                        "factory must be retried after timeout/disconnect"
                    );
                    println!("EXHAUSTED {end}");
                    return Ok(true);
                }
                assert_eq!(
                    expected,
                    delivery.position(),
                    "cursor advances only on accepting"
                );
                Ok(false)
            })?;
        }
        _ => return Err("unknown subscription mode".into()),
    }
    Ok(())
}

fn check_frames(expected: &mut i64, position: i64, mut block: &[u8]) {
    assert_eq!(*expected, position, "no gaps or duplicate positions");
    while !block.is_empty() {
        let (header, frame, tail) = split_frame(block).expect("valid Aeron data frame");
        assert_eq!(777, header.reserved_value, "preserved reserved value");
        assert_eq!(b"java", &frame[32..36], "preserved payload");
        *expected += frame.len() as i64;
        block = tail;
    }
}

fn until(mut check: impl FnMut() -> Result<bool, Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(16);
    while !check()? {
        if Instant::now() >= deadline {
            return Err("subscription did not reach expected state".into());
        }
        std::thread::sleep(Duration::from_micros(50));
    }
    Ok(())
}
