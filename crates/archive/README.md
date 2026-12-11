# aerolith-archive

A native Rust implementation of Aeron Archive with a caller-driven service,
control client, and embedded storage. Version 0.1 targets the disk and wire
formats of Aeron 1.54.3.

## Embedded storage

Use a fresh directory. The application supplies event bytes and Aerolith
handles frame headers, alignment, and term rollover in-process.

```rust,no_run
use aerolith_archive::storage::{ArchiveStorage, RecordingSpec, StorageConfig};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut archive = ArchiveStorage::open("fresh-archive", StorageConfig::default())?;
    let recording = archive.start_recording(RecordingSpec::embedded(44))?;
    archive.append_event(recording, b"application event")?;
    archive.stop_recording(recording)?;

    let mut reader = archive.event_reader(recording)?;
    assert_eq!(reader.next_event()?, Some(b"application event".as_slice()));
    assert_eq!(reader.next_event()?, None);
    archive.close()?;
    Ok(())
}
```

Each event must fit one frame. The default limit is 992 payload bytes. Writes
are synchronous calls, and storage durability follows the chosen sync policy.

## Aeron service and client

Supply a transport implementation to the service or control client to work
with a running Media Driver. The experimental native adapter and its
`aeron-rs` patch live in the repository and are distributed separately from
this crate. See the [repository quickstart](https://github.com/hanar3/aerolith#run-with-pinned-aeron)
and [compatibility matrix](https://github.com/hanar3/aerolith/blob/main/docs/compatibility.md).

The Archive APIs require Unix. The initial support scope is Linux and macOS,
with Rust 1.92 as the minimum supported Rust version. See the
[release policy](https://github.com/hanar3/aerolith/blob/main/docs/release-policy.md)
for supported interfaces and limitations.

Licensed under Apache-2.0. See the packaged LICENSE and NOTICE files.
