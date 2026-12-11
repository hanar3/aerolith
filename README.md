# Aerolith

Aerolith is a native Rust implementation of the Aeron Archive service and
client. It can run in-process for embedded storage or use a replaceable
transport with an external Aeron Media Driver. The MVP targets Aeron **1.54.3**, pinned at
`eb673942a2e9f8e24978be56c38357b41f2c250f`.

The verified scenarios cover recording, replay, catalog queries, storage
management, replication, and replay-to-live delivery. The workspace contains
the Archive library, binary codecs, and an offline inspection and recovery
tool. The standalone adapter is experimental and uses the pinned
`aeron-rs` 0.1.8 package with the patch checked into this repository.
See the [compatibility matrix](docs/compatibility.md) for tested platforms,
channel combinations, and outstanding gaps.

## Archive Explorer

The [local browser explorer](tools/archive-explorer/README.md) lists recordings,
previews stored frames, and saves text entries to new recordings in a stopped
archive.

## Quickstart from crates.io

On Linux or macOS with Rust **1.92 or newer**, add
[`aerolith-archive`](https://crates.io/crates/aerolith-archive) to your application
with `cargo add aerolith-archive@0.1.0`. Cargo resolves the codec dependency
automatically.

### Record and replay in a fresh project

The application supplies event payloads. Aerolith handles the framing and
stores a local archive without IPC or a Media Driver.

```sh
cargo new --bin aerolith-demo
cd aerolith-demo
cargo add aerolith-archive@0.1.0

cat > src/main.rs <<'RS'
use aerolith_archive::storage::{ArchiveStorage, RecordingSpec, StorageConfig};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut archive = ArchiveStorage::open("demo-archive", StorageConfig::default())?;
    let recording = archive.start_recording(RecordingSpec::embedded(44))?;
    for event in [b"order received".as_slice(), b"order filled".as_slice()] {
        archive.append_event(recording, event)?;
    }
    archive.stop_recording(recording)?;

    let mut reader = archive.event_reader(recording)?;
    while let Some(event) = reader.next_event()? {
        println!("{}", std::str::from_utf8(event)?);
    }
    println!("Recording ID: {}", recording.0);
    archive.close()?;
    Ok(())
}
RS

cargo run
```

On the first run, this prints both events in order and `Recording ID: 0`.
The archive stays in `demo-archive`. Each event must fit in one frame. The
default limit is 992 payload bytes.

### Install and use the archive tool

```sh
cargo install --locked aerolith-archive --version 0.1.0
aerolith-archive-tool list demo-archive
aerolith-archive-tool verify demo-archive 0
```

Run the last two commands from the demo directory. Use the recording ID
from the first column of `list` when verifying another recording.

## Build and verify

Install Rust **1.92 or newer** on Linux or macOS. The workspace tests run
without a Media Driver. Use a fresh directory for the following storage
round trip. It creates a sample recording, reads it back, and checks the
offline inspector.

```sh
cargo test --locked --workspace
cargo build --locked -p aerolith-archive --bin aerolith-archive-tool --example storage_handoff

work=$(mktemp -d)
target/debug/examples/storage_handoff write "$work/archive" 0
target/debug/examples/storage_handoff read "$work/archive" 0 rust
target/debug/aerolith-archive-tool list "$work/archive"
target/debug/aerolith-archive-tool verify "$work/archive" 0
```

Keep recovery and repair commands offline. Use the same checksum mode that
the archive directory was created with.

## Run with pinned Aeron

Install JDK 25, Python 3.12 or newer with tar data filter support, Git, curl,
and patch. Set `JAVA_HOME` to the JDK directory. In the same shell as above,
obtain the pinned Aeron checkout and build its runnable JAR.

```sh
git clone https://github.com/aeron-io/aeron.git "$work/aeron"
git -C "$work/aeron" checkout --detach eb673942a2e9f8e24978be56c38357b41f2c250f
(cd "$work/aeron" && ./gradlew :aeron-all:shadowJar)

curl --fail --location \
  https://static.crates.io/crates/aeron-rs/aeron-rs-0.1.8.crate \
  --output "$work/aeron-rs.crate"
python3 tools/native-recording/build.py "$work/aeron-rs.crate" --release
```

The adapter build verifies the source package checksum before patching it.
Run the end-to-end fixture from the Aerolith checkout. It launches its own
drivers and archives and checks replication, replay merge and persistent
recovery against the pinned Java implementation.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/replication_interop.py \
  --jdk "$JAVA_HOME" \
  --jar "$work/aeron/aeron-all/build/libs/aeron-all-1.54.3.jar" \
  --native tools/native-recording/target/release/aerolith-native-recording
```

For standalone operation, start the pinned Media Driver, then run
`aerolith-native-recording DRIVER_DIRECTORY ARCHIVE_DIRECTORY` with stdin
open. Connect using the same driver directory, request channel `aeron:ipc`,
and request stream 10. After `READY`, the adapter serves Archive requests.
Press Enter or close stdin to shut it down cleanly.

## Integration example

[Trading simulator capture and replay](docs/trading-sim-integration.md) shows
how to attach Aerolith to an existing event pipeline.

With the local driver and Aerolith already running, try the Rust
[`aeron-rs` example](crates/archive/examples/aeron_application/example.rs).
The adapter build above builds the example alongside the server.
Use a local test driver with streams 4100 and 4101 available.

```sh
tools/native-recording/target/release/examples/aeron_application "$DRIVER_DIR"
```

The example connects to the Media Driver with `aeron-rs` and keeps its
publisher on that connection. A separate Aerolith control session asks
the Archive to record the existing channel and stream. The original
`aeron-rs` connection subscribes to replay on a separate stream and feeds
replayed inputs through the same handler.

For a checkout-based demo of in-process archiving, see the
[embedded Rust example](crates/archive/examples/application_integration.rs).
It passes encoded event bytes to `ArchiveStorage::append_event` and reads
the original payloads with `event_reader`. Aerolith writes the framing.
Each event must fit in one frame, up to the recording MTU minus 32 bytes.

```sh
cargo run --locked -p aerolith-archive --example application_integration -- "$(mktemp -d)/archive"
```

## Project status

See the [release policy](docs/release-policy.md) and [changelog](CHANGELOG.md).
See the [roadmap](docs/roadmap.md#next-roadmap) for follow-up work and the
[benchmark results](docs/benchmarking.md#linux-x86_64-results) for the current
IPC baseline. Follow [AGENTS.md](AGENTS.md) when contributing and see
[SECURITY.md](SECURITY.md) for reporting security issues.

## License

Aerolith is licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for
Aeron and `aeron-rs` attribution. The upstream schemas retain their
[original license](crates/codec/schema/LICENSE). The Archive and codec crates
target crates.io. The native tools and fuzz harness are repository-only.
