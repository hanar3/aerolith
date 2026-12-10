//! Interoperability driver for the public caller-driven Archive client.

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use aerolith_archive::client::{
    ArchiveClient, ClientConfig, ClientError, Event, PositionKind, Request, SourceLocation,
};
use aerolith_archive::recording::RecordingTransport;
use aerolith_archive::storage::RecordingId;

use super::adapter::NativeTransport;
use super::security_check::FixtureCredentials;

pub fn run(directory: &str, expect_challenge: bool) -> Result<(), Box<dyn Error>> {
    let challenged = Rc::new(Cell::new(false));
    let mut client = ArchiveClient::connect(
        NativeTransport::connect(directory.into())?,
        FixtureCredentials(Rc::clone(&challenged)),
        ClientConfig::default(),
    )?;
    assert!(matches!(
        next(&mut client)?,
        Event::Connected {
            archive_id: Some(_),
            ..
        }
    ));

    assert_eq!(challenged.get(), expect_challenge, "handshake challenge");

    let id = RecordingId(0);
    let correlation = client.begin(Request::ListRecording { id })?;
    assert!(matches!(
        client.begin(Request::ListRecording { id }),
        Err(ClientError::Busy)
    ));
    let Event::Recording {
        correlation: actual,
        descriptor,
        last: true,
    } = next(&mut client)?
    else {
        return Err("expected recording descriptor".into());
    };
    assert_eq!(actual, correlation);
    assert_eq!(descriptor.id, id);
    assert_eq!(descriptor.stop_position, Some(64));

    let correlation = client.begin(Request::ListRecordings {
        from: RecordingId(i64::MAX),
        count: 5,
        filter: None,
    })?;
    assert!(
        matches!(next(&mut client)?, Event::ListingEnd { correlation: id, .. } if id == correlation)
    );
    let correlation = client.begin(Request::RecordingPosition {
        id,
        kind: PositionKind::Stop,
    })?;
    assert!(
        matches!(next(&mut client)?, Event::Response { correlation: id, relevant_id: 64 } if id == correlation)
    );

    let correlation = client.begin(Request::StartRecording {
        channel: "aeron:ipc",
        stream: 198,
        source: SourceLocation::Local,
        auto_stop: false,
    })?;
    let Event::Response {
        correlation: actual,
        relevant_id: subscription,
    } = next(&mut client)?
    else {
        return Err("expected recording start response".into());
    };
    assert_eq!(actual, correlation);
    let correlation = client.begin(Request::ListSubscriptions {
        from: 0,
        count: 2,
        stream: Some(198),
        channel: "ipc",
    })?;
    assert!(matches!(next(&mut client)?, Event::Subscription {
        correlation: actual, subscription: id, stream: 198, last: false, ..
    } if actual == correlation && id == subscription));
    assert!(matches!(next(&mut client)?, Event::ListingEnd {
        correlation: actual, next_id: None,
    } if actual == correlation));
    client.begin(Request::StopRecording { subscription })?;
    assert!(matches!(next(&mut client)?, Event::Response { .. }));

    let correlation = client.begin(Request::Replay {
        id,
        position: 0,
        length: 64,
        channel: "aeron:ipc",
        stream: 87,
        counter: None,
    })?;
    let Event::Response {
        correlation: received,
        relevant_id: replay,
    } = next(&mut client)?
    else {
        return Err("expected replay start response".into());
    };
    assert_eq!(received, correlation);
    let mut data = NativeTransport::connect(directory.into())?;
    let subscription = data.subscribe(&format!("aeron:ipc?session-id={}", replay as i32), 87)?;
    let start = std::time::Instant::now();
    let mut images = Vec::new();
    let mut payload = [0; 64];
    'replay: loop {
        assert!(start.elapsed() < Duration::from_secs(5), "replay fragment");
        data.drive()?;
        data.images(subscription, 1, &mut images)?;
        for &image in &images {
            if let Some(size) = data.poll_control(subscription, image, &mut payload)? {
                assert_eq!(&payload[..size], b"java");
                break 'replay;
            }
        }
        thread::yield_now();
    }
    data.remove_subscription(subscription)?;
    client.begin_close()?;
    assert!(matches!(next(&mut client)?, Event::Closed));
    Ok(())
}

fn next(
    client: &mut ArchiveClient<NativeTransport, FixtureCredentials>,
) -> Result<Event, Box<dyn Error>> {
    loop {
        if let Some(event) = client.poll()? {
            return Ok(event);
        }
        thread::sleep(Duration::from_micros(50));
    }
}
