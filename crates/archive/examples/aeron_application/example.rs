//! Connect an existing Aeron publisher to Aerolith using the same local driver.
//! Build with tools/native-recording/build.py and pass the running driver directory.
//! Aerolith must also be listening on local IPC request stream 10.

#[path = "../../../../tools/native-recording/src/adapter.rs"]
mod adapter;

use std::error::Error;
use std::ffi::CString;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use adapter::NativeTransport;
use aerolith_archive::client::{
    ArchiveClient, ClientConfig, ClientError, Event, PositionKind, Request, SourceLocation,
};
use aeron_rs::aeron::Aeron;
use aeron_rs::concurrent::atomic_buffer::AtomicBuffer;
use aeron_rs::context::Context;
use aeron_rs::utils::errors::AeronError;

type Client = ArchiveClient<NativeTransport>;
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let directory = std::env::args()
        .nth(1)
        .ok_or("expected the running driver's directory")?;
    // In an existing application, keep this client and publisher.
    let channel = "aeron:ipc?term-length=64k|mtu=1024";
    let stream = 4100;
    let replay_stream = 4101;
    let mut context = Context::new();
    context.set_aeron_dir(directory.clone());
    context.set_use_conductor_agent_invoker(true);
    let mut aeron = Aeron::new(context)?;
    let publication_id = aeron.add_publication(CString::new(channel)?, stream)?;
    let publisher = wait(|| {
        aeron.conductor_agent_invoker().invoke();
        match aeron.find_publication(publication_id) {
            Ok(publisher) => Ok(Some(publisher)),
            Err(AeronError::PublicationNotReady(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    })?;

    // Open a separate Archive control session on the same running driver.
    let mut client = ArchiveClient::connect(
        NativeTransport::connect(directory)?,
        (),
        ClientConfig::default(),
    )?;
    receive(&mut client, |event| {
        matches!(event, Event::Connected { .. }).then_some(())
    })?;
    let subscription = command(
        &mut client,
        Request::StartRecording {
            channel,
            stream,
            source: SourceLocation::Local,
            auto_stop: false,
        },
    )?;
    let inputs = [3_i64, -2, 5];
    let mut live = 0;
    let mut end = 0;
    for input in inputs {
        let mut bytes = input.to_le_bytes();
        end = wait(|| {
            aeron.conductor_agent_invoker().invoke();
            let publisher = publisher
                .lock()
                .map_err(|_| io::Error::other("publisher lock poisoned"))?;
            match publisher.offer(AtomicBuffer::wrap_slice(&mut bytes)) {
                Ok(position) => Ok(Some(i64::try_from(position)?)),
                Err(
                    AeronError::BackPressured | AeronError::AdminAction | AeronError::NotConnected,
                ) => Ok(None),
                Err(error) => Err(error.into()),
            }
        })?;
        handle_input(&mut live, input);
    }
    let (id, start) = receive(&mut client, |event| match event {
        Event::Signal(signal) if signal.subscription == subscription && signal.signal == 0 => {
            Some((signal.recording, signal.position))
        }
        _ => None,
    })?;
    wait(|| {
        let position = command(
            &mut client,
            Request::RecordingPosition {
                id,
                kind: PositionKind::Active,
            },
        )?;
        Ok((position == end).then_some(()))
    })?;
    command(&mut client, Request::StopRecording { subscription })?;
    wait(|| {
        let position = command(
            &mut client,
            Request::RecordingPosition {
                id,
                kind: PositionKind::Stop,
            },
        )?;
        Ok((position == end).then_some(()))
    })?;

    let replay = command(
        &mut client,
        Request::Replay {
            id,
            position: start,
            length: end - start,
            channel,
            stream: replay_stream,
            counter: None,
        },
    )?;
    let replay_channel = format!("{channel}|session-id={}", replay as i32);
    let replay_id = aeron.add_subscription(CString::new(replay_channel)?, replay_stream)?;
    let replay_subscription = wait(|| {
        aeron.conductor_agent_invoker().invoke();
        match aeron.find_subscription(replay_id) {
            Ok(subscription) => Ok(Some(subscription)),
            Err(AeronError::SubscriptionNotReady(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    })?;

    let mut replayed = 0;
    for expected in inputs {
        let input = wait(|| {
            aeron.conductor_agent_invoker().invoke();
            let mut subscription = replay_subscription
                .lock()
                .map_err(|_| io::Error::other("subscription lock poisoned"))?;
            let mut input = None;
            subscription.poll(
                &mut |buffer, offset, length, header| {
                    // The example's 8-byte events fit in one fragment.
                    if length == 8 && header.flags() & 0xc0 == 0xc0 {
                        let bytes = buffer.as_sub_slice(offset, length);
                        input = Some(i64::from_le_bytes(bytes.try_into().expect("8-byte event")));
                    }
                },
                1,
            );
            Ok(input)
        })?;
        assert_eq!(input, expected);
        handle_input(&mut replayed, input);
    }
    client.begin_close()?;
    receive(&mut client, |event| {
        matches!(event, Event::Closed).then_some(())
    })?;
    assert_eq!(live, replayed);
    println!(
        "Recording {}: live total {live}, replayed total {replayed}",
        id.0
    );
    Ok(())
}

fn handle_input(total: &mut i64, input: i64) {
    *total += input;
}

fn command(client: &mut Client, request: Request<'_>) -> Result<i64> {
    let expected = client.begin(request)?;
    receive(client, |event| match event {
        Event::Response {
            correlation,
            relevant_id,
        } if correlation == expected => Some(relevant_id),
        _ => None,
    })
}

fn receive<T>(client: &mut Client, mut accept: impl FnMut(Event) -> Option<T>) -> Result<T> {
    wait(|| match client.poll()? {
        Some(Event::Rejected(error)) => Err(ClientError::Rejected(error).into()),
        Some(event) => Ok(accept(event)),
        None => Ok(None),
    })
}

fn wait<T>(mut poll: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = poll()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for Aeron or Archive progress".into());
        }
        thread::sleep(Duration::from_micros(50));
    }
}
