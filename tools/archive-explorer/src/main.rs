#![deny(unsafe_op_in_unsafe_fn)]

use std::error::Error;
use std::io::{self, Read};

use aerolith_archive::storage::{
    ArchiveStorage, Checksum, RecordingId, RecordingSpec, StorageConfig, SyncLevel,
};
use serde_json::{Value, json};

const PAGE_SIZE: usize = 50;
const PREVIEW_SIZE: usize = 50;
const MAX_BATCH: usize = 100;
const MAX_PAYLOAD: usize = 992;
const MAX_BODY: usize = 640 * 1024;

enum Request {
    List(i64),
    Preview(RecordingId),
    Add(i32, Vec<String>),
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let directory = args.next().ok_or("expected an archive directory")?;
    let request = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("list") => Request::List(number(args.next())?),
        Some("preview") => Request::Preview(RecordingId(number(args.next())?)),
        Some("add") => {
            let stream = number(args.next())?;
            let mut body = Vec::new();
            io::stdin()
                .take(MAX_BODY as u64 + 1)
                .read_to_end(&mut body)?;
            if body.len() > MAX_BODY {
                return Err("entry batch is too large".into());
            }
            let entries: Vec<String> = serde_json::from_slice(&body)?;
            if entries.is_empty()
                || entries.len() > MAX_BATCH
                || entries
                    .iter()
                    .any(|entry| entry.is_empty() || entry.len() > MAX_PAYLOAD)
            {
                return Err("provide 1–100 entries of 1–992 UTF-8 bytes each".into());
            }
            Request::Add(stream, entries)
        }
        _ => return Err("expected list, preview or add".into()),
    };

    let checksum = match args.next() {
        None => None,
        Some(value) => match value.to_str() {
            Some("crc32") => Some(Checksum::Crc32),
            Some("crc32c") => Some(Checksum::Crc32c),
            _ => return Err("expected crc32 or crc32c".into()),
        },
    };
    let config = StorageConfig {
        checksum,
        catalog_sync: SyncLevel::DataAndMetadata,
        segment_sync: SyncLevel::DataAndMetadata,
        ..StorageConfig::default()
    };
    let mut archive = ArchiveStorage::open(directory, config)?;
    let result = execute(&mut archive, request);
    let closed = archive.close();
    let result = result?;
    closed?;
    println!("{result}");
    Ok(())
}

fn number<T: std::str::FromStr>(arg: Option<std::ffi::OsString>) -> Result<T, &'static str> {
    arg.as_deref()
        .and_then(|arg| arg.to_str())
        .and_then(|arg| arg.parse().ok())
        .ok_or("invalid numeric argument")
}

fn execute(archive: &mut ArchiveStorage, request: Request) -> Result<Value, Box<dyn Error>> {
    match request {
        Request::List(start) => {
            let mut descriptors = archive
                .recordings_from(RecordingId(start), PAGE_SIZE + 1)
                .collect::<Result<Vec<_>, _>>()?;
            let next = (descriptors.len() > PAGE_SIZE)
                .then(|| descriptors.pop().unwrap().id.0.to_string());
            let recordings: Vec<_> = descriptors
                .iter()
                .map(|recording| {
                    json!({
                        "id": recording.id.0.to_string(),
                        "stream": recording.stream.stream_id,
                        "channel": recording.stream.original_channel,
                        "source": recording.stream.source_identity,
                        "start": recording.stream.start_position.to_string(),
                        "stop": recording.stop_position.map(|position| position.to_string()),
                    })
                })
                .collect();
            Ok(json!({ "recordings": recordings, "next": next }))
        }
        Request::Preview(id) => {
            let descriptor = archive.recording(id)?.ok_or("unknown recording")?;
            let mut reader = archive.reader(id)?;
            let mut buffer = vec![0; descriptor.stream.mtu_length as usize];
            let mut frames = Vec::new();
            for _ in 0..PREVIEW_SIZE {
                let Some(frame) = reader.next(&mut buffer)? else {
                    break;
                };
                let payload = &frame.bytes[32..frame.bytes.len().min(frame.header.frame_length)];
                let preview = &payload[..payload.len().min(256)];
                let text = std::str::from_utf8(preview).ok().filter(|value| {
                    value
                        .chars()
                        .all(|ch| !ch.is_control() || matches!(ch, '\r' | '\n' | '\t'))
                });
                let hex = text.is_none().then(|| {
                    use std::fmt::Write;
                    let mut hex = String::with_capacity(preview.len() * 2);
                    for byte in preview {
                        write!(hex, "{byte:02x}").unwrap();
                    }
                    hex
                });
                frames.push(json!({
                    "position": frame.position.to_string(),
                    "kind": format!("{:?}", frame.header.kind),
                    "flags": format!("{:02x}", frame.header.flags),
                    "bytes": payload.len(),
                    "text": text,
                    "hex": hex,
                    "truncated": payload.len() > preview.len(),
                }));
            }
            Ok(json!({
                "frames": frames,
                "more": Some(reader.position()) != descriptor.stop_position,
            }))
        }
        Request::Add(stream, entries) => {
            let id = archive.start_recording(RecordingSpec::embedded(stream))?;
            for (index, entry) in entries.iter().enumerate() {
                if let Err(error) = archive.append_event(id, entry.as_bytes()) {
                    return Err(format!("Recording {} failed at entry {}. Check the archive before retrying. {error}", id.0, index + 1).into());
                }
            }
            let stop = archive.stop_recording(id).map_err(|error| {
                format!(
                    "Could not stop recording {}. Check the archive before retrying. {error}",
                    id.0
                )
            })?;
            Ok(json!({ "id": id.0.to_string(), "stop": stop.to_string(), "count": entries.len() }))
        }
    }
}
