//! Standalone qualification probe for an external Media Driver and aeron-rs 0.1.8.
#![forbid(unsafe_code)]

use std::error::Error;
use std::ffi::CString;
use std::thread;
use std::time::{Duration, Instant};

use aeron_rs::aeron::Aeron;
use aeron_rs::concurrent::atomic_buffer::{AlignedBuffer, AtomicBuffer};
use aeron_rs::context::Context;
use aeron_rs::utils::errors::{AeronError, GenericError};

fn wait<T>(
    operation: &str,
    mut poll: impl FnMut() -> Result<Option<T>, AeronError>,
) -> Result<T, Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Some(value) = poll()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out during {operation}").into());
        }
        thread::yield_now();
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let directory = arguments.next().ok_or("missing Media Driver directory")?;
    let channel = CString::new(arguments.next().ok_or("missing Aeron channel")?)?;
    let mut context = Context::new();
    context.set_aeron_dir(directory);
    context.set_media_driver_timeout(4_000);
    let mut client = Aeron::new(context)?;
    println!("attached to CnC");

    let subscription = client.add_subscription(channel.clone(), 1_901)?;
    let subscription = wait("subscription registration", || {
        match client.find_subscription(subscription) {
            Err(AeronError::SubscriptionNotReady(_)) => Ok(None),
            result => result.map(Some),
        }
    })?;
    let publication = client.add_exclusive_publication(channel, 1_901)?;
    let publication = wait("exclusive publication registration", || {
        match client.find_exclusive_publication(publication) {
            Err(AeronError::Generic(GenericError::ExclusivePublicationNotReadyYet { .. })) => {
                Ok(None)
            }
            result => result.map(Some),
        }
    })?;
    println!("received subscription and publication registrations");

    let payload = *b"Aerolith M1";
    let send_buffer = AlignedBuffer::with_capacity(i32::try_from(payload.len())?);
    let send_view = AtomicBuffer::from_aligned(&send_buffer);
    send_view.put_bytes(0, &payload);
    let position = wait("payload publication", || {
        match publication.lock().unwrap().offer(send_view) {
            Err(AeronError::NotConnected | AeronError::BackPressured | AeronError::AdminAction) => {
                Ok(None)
            }
            result => result.map(Some),
        }
    })?;

    wait("payload receipt", || {
        let mut received = None;
        subscription.lock().unwrap().poll(
            &mut |bytes: &AtomicBuffer, offset, length, _: &_| {
                assert_eq!(length as usize, payload.len());
                let mut actual = [0u8; 11];
                bytes.get_bytes(offset, &mut actual);
                received = Some(actual);
            },
            1,
        );
        Ok(received)
    })
    .and_then(|received| {
        if received == payload {
            Ok(())
        } else {
            Err("received payload differed".into())
        }
    })?;

    println!("payload and subscription verified at publication position {position}");
    Ok(())
}
