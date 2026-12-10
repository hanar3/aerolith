# Compatibility baseline

Target upstream **1.54.3**, Git commit **eb673942a2e9f8e24978be56c38357b41f2c250f**. This is the baseline for implementation. See [M1 reference verification](#m1-reference-verification) for observed results and remaining runtime gates. Treat the driver, control protocol, stored bytes and platform as separate compatibility axes.

| Interface | Pinned contract | Evidence required |
| --- | --- | --- |
| Archive wire | SBE schema 101, version 14, little-endian. Connect negotiation protocol 1.12.0 in `AeronArchive.Configuration`. | Java and C clients to Rust, Rust client to Java. Old acting-version vectors and explicitly supported client versions. |
| Driver/client ABI | 1.54.3 CnC and command/broadcast, log metadata, counter layout and ordering | Same-host Rust client against Java and C drivers, mappings and lifecycle verified separately |
| Catalog and segments | Upstream major 3 catalog and mark format family, with exact 1.54.3 behavior as the initial read/write scope | Two-way handoff with real directories and semantic/byte checks |
| Mark header | Mark SBE schema 100, version 2, template 200, 128-byte body; mark semantic version 3.1.0 | Start, heartbeat, stale/active owner, directory link and external tool inspection |
| Platforms | Linux x86_64 first. macOS and Linux ARM64 are portability targets pending validation. | OS/filesystem/CPU test matrix and architecture-specific transport checks |

## Control encoding and behavior

The 8-byte wire header contains four little-endian uint16 values in order: fixed block length, template ID, schema ID and acting version. Decode variable fields from the acting block length. Preserve each schema default/null, numeric IDs and signedness, data versus ASCII fields, field ordering and operation-version behavior. SBE variable lengths are uint32. Enforce message-local bounds before allocation. Verify unknown templates, truncated headers and bad lengths against upstream handling. The four control response categories and specific errors are distinct. An accepted request, a recording signal and a durable state change can occur at different times.

Use `ControlSessionAdapter`, `ControlRequestDecoders`, `ControlSession`, `ArchiveConductor`, `ArchiveProxy` and `AeronArchive.AsyncConnect` to pin behavior for challenge exchange, connect version gates, per-template authorization, response-channel correlation, signals, timeouts and backpressure. Archive ID discovery uses a distinct version threshold. Check legacy request templates individually before advertising older clients. [Archive SBE schema][schema] · [Java client][client]

## Directory layout and position rules

- **`archive.catalog`.** The initial little-endian 32-byte catalog header encodes version (offset 0), header length (4), next ID (8) and alignment (16). New catalogs store header length 32 and cache-line alignment (64), with the first descriptor at offset 32. The offline catalog path has a legacy zero-alignment fallback of 1024 for both alignment and first offset. A descriptor has a 32-byte header with length, state and checksum followed by the descriptor body (80-byte fixed block, then three uint32-length ASCII fields and alignment padding). Use upstream `Catalog` rules for zero length, states, identifier recovery, indexing and checksum coverage when creating or updating entries. A catalog body omits the outer wire header. The control listing path supplies a new session and correlation ID.
- **`<recordingId>-<segmentBasePosition>.rec`.** Positions count aligned frame bytes, including padding. For valid inputs, let `baseTerm = startPosition - (startPosition & (termLength - 1))`. The segment base is `baseTerm + floor((position - baseTerm) / segmentLength) * segmentLength`. Validate the power-of-two configuration constraints against upstream and use checked arithmetic. A late-join first file can have an unwritten prefix. Use the 32-byte Aeron data header and 32-byte frame alignment. Data is written as aligned blocks, while a padding block writes its header and advances its full logical length. Keep original fragment flags and reserved value. With recording checksums, store the payload-plus-alignment checksum in the session-ID slot for data frames, and restore publication identity during replay as upstream does.
- **`archive-mark.dat`.** Modern layout has an 8-byte message header and a mark header body plus variable fields within the 8 KiB header area, followed by the configured error buffer and page rounding. The heartbeat and readiness/version fields have ordering implications. Support the `archive-mark.lnk` convention for a separate mark directory. Verify directory ownership with Java tooling and a concurrent opener before enabling writes.
- **Durability and recovery.** Segment and catalog sync levels are separately configured, with catalog level at least as high as segment level. The levels are 0 (no requested force), 1 (data), and 2 (data and metadata). Match upstream file and directory sync events separately. `Catalog.refreshCatalog` and `recoverStopOffset` recover entries with unknown stop position. Recovery selects the highest matching segment and scans aligned frames until a nonpositive length or the file limit. For a suspected torn page-straddling tail, startup can reject the directory and direct operators to ArchiveTool verify. A valid checksum or observed data across the pages can satisfy the upstream tail heuristic. Verify the tool’s selected repair behavior separately from startup. A successful ordinary write does not establish power-loss durability.

[Catalog][catalog] · [Recording writer][writer] · [Mark file][mark] · [Mark schema][markschema] · [Frame descriptor][frame]

## Compatibility gates

1. Generate wire vectors from the pinned reference encoders and malformed/older-version guards for Rust. Keep reproducible data and expected version, template and bytes. Compare semantic responses over a real driver.
2. Produce equivalent Java and Rust directories from matched IPC and UDP workloads. Close cleanly before handing each directory to the other writer. Inspect/list/replay, extend in each direction, and compare frames, descriptors, positions and catalog/mark structure. Cover checksum modes, rollover, padding, sparse prefixes and durability settings.
3. Repeat with faulted directories and explicit offline tooling modes. Preserve the original fixture and compare mutations, irrecoverable errors and restart idempotence. Exercise upstream historical migrations (0→1→2→3) on copied fixtures before offering them. Open legacy or future variants only within an evidence-backed support matrix.
4. Pin the SBE generator, inputs and output digest. Start the evaluation with upstream's pinned SBE tool 1.42.1 and assess its Rust target for schema coverage including versioned fields and bounded decoding. If checked generation requires wrapping, keep unsafe or unchecked generated behavior behind a validated interface. Consider a narrow schema-driven generator only if that route fails the corpus. [Official SBE project](https://github.com/aeron-io/simple-binary-encoding)

## Template inventory

The schema lists these templates. Treat storage-only headers and control messages according to their own framing. Version and field defaults remain defined by the source schema. [Pinned schema][schema]

| ID | Template | Template since version |
| ---: | --- | ---: |
| 1 | `ControlResponse` | 0 |
| 3 | `CloseSessionRequest` | 0 |
| 4 | `StartRecordingRequest` | 0 |
| 5 | `StopRecordingRequest` | 0 |
| 6 | `ReplayRequest` | 0 |
| 7 | `StopReplayRequest` | 0 |
| 8 | `ListRecordingsRequest` | 0 |
| 9 | `ListRecordingsForUriRequest` | 0 |
| 10 | `ListRecordingRequest` | 0 |
| 11 | `ExtendRecordingRequest` | 0 |
| 12 | `RecordingPositionRequest` | 0 |
| 13 | `TruncateRecordingRequest` | 0 |
| 14 | `StopRecordingSubscriptionRequest` | 0 |
| 15 | `StopPositionRequest` | 0 |
| 16 | `FindLastMatchingRecordingRequest` | 0 |
| 17 | `ListRecordingSubscriptionsRequest` | 0 |
| 18 | `BoundedReplayRequest` | 0 |
| 19 | `StopAllReplaysRequest` | 0 |
| 20 | `CatalogHeader` | 0 |
| 21 | `RecordingDescriptorHeader` | 0 |
| 22 | `RecordingDescriptor` | 0 |
| 23 | `RecordingSubscriptionDescriptor` | 0 |
| 24 | `RecordingSignalEvent` | 0 |
| 50 | `ReplicateRequest` | 0 |
| 51 | `StopReplicationRequest` | 0 |
| 52 | `StartPositionRequest` | 0 |
| 53 | `DetachSegmentsRequest` | 0 |
| 54 | `DeleteDetachedSegmentsRequest` | 0 |
| 55 | `PurgeSegmentsRequest` | 0 |
| 56 | `AttachSegmentsRequest` | 0 |
| 57 | `MigrateSegmentsRequest` | 0 |
| 58 | `AuthConnectRequest` | 0 |
| 59 | `Challenge` | 0 |
| 60 | `ChallengeResponse` | 0 |
| 61 | `KeepAliveRequest` | 0 |
| 62 | `TaggedReplicateRequest` | 0 |
| 63 | `StartRecordingRequest2` | 0 |
| 64 | `ExtendRecordingRequest2` | 0 |
| 65 | `StopRecordingByIdentityRequest` | 0 |
| 66 | `ReplicateRequest2` | 6 |
| 67 | `MaxRecordedPositionRequest` | 9 |
| 68 | `ArchiveIdRequest` | 9 |
| 101 | `RecordingStarted` | 0 |
| 102 | `RecordingProgress` | 0 |
| 103 | `RecordingStopped` | 0 |
| 104 | `PurgeRecordingRequest` | 5 |
| 105 | `ReplayTokenRequest` | 10 |
| 106 | `Ping` | 11 |
| 107 | `UpdateChannelRequest` | 13 |

[schema]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/resources/archive/aeron-archive-codecs.xml
[markschema]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/resources/archive/aeron-archive-mark-codecs.xml
[catalog]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/Catalog.java
[writer]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/RecordingWriter.java
[mark]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/ArchiveMarkFile.java
[client]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/client/AeronArchive.java
[frame]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-client/src/main/java/io/aeron/logbuffer/FrameDescriptor.java

## M1 reference verification

The workspace builds with Rust 1.92 and has no third-party Rust runtime dependencies. The standalone native probe and fuzz harness use separate lockfiles.

```sh
python3 tools/generate_schema.py --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
JAVA_HOME=/path/to/jdk tools/reference/vectors.sh /path/to/aeron-all-1.54.3.jar /path/to/sbe-all-1.42.1.jar
```

The reference harness compares all 49 Archive templates and the mark template with the Java codecs. It generates C codecs separately with SBE 1.42.1 and compares authentication connect and control response vectors. Known-version decoding checks fixed and variable bounds. Higher acting versions can carry additional trailing fields. Catalog records use their own framing and body decoder. See M2 storage verification for cross-runtime directory handoffs.

| Maven artifact | SHA-256 |
| --- | --- |
| `io.aeron:aeron-all:1.54.3` | `b801d0ef08aebddbeabd4363a05b83a1754fb6bacba186beb90403b295efacab` |
| `uk.co.real-logic:sbe-all:1.42.1` | `97de6dd7999f20e9ca2383efd3189a0aa117b0a4d3432f13a393ecff67b2479e` |

The ARM64 macOS workspace passed a 50,000-case decoder fuzz smoke test with cargo-fuzz 0.13.2 and nightly-2026-09-15. The run used this seed corpus and command.

```sh
corpus=$(mktemp -d)
python3 - "$corpus" <<'PY'
from pathlib import Path
import sys

corpus = Path(sys.argv[1])
for line in Path("crates/codec/tests/fixtures/java.tsv").read_text().splitlines():
    schema, template, _, encoded = line.split("\t")
    (corpus / f"{schema}-{template}").write_bytes(bytes.fromhex(encoded))
frame = bytearray(64)
frame[:4] = (55).to_bytes(4, "little")
frame[5:8] = bytes([192, 1, 0])
(corpus / "frame").write_bytes(frame)
PY
cargo +nightly-2026-09-15 fuzz run decode "$corpus" -- -runs=50000 -max_len=4096 -seed=1043
```

### Native candidate result

Build `aeronmd` from the pinned Aeron checkout with CMake. The M1 probe build used `BUILD_AERON_ARCHIVE_API`, `AERON_TESTS`, `AERON_UNIT_TESTS`, `AERON_SYSTEM_TESTS`, `AERON_BUILD_SAMPLES` and `AERON_BUILD_DOCUMENTATION` set to `OFF`. Java uses the Maven artifact above.

```sh
cargo build --manifest-path tools/native-probe/Cargo.toml --locked
python3 tools/reference/driver_probe.py \
  --probe tools/native-probe/target/debug/aerolith-native-probe \
  --aeronmd /path/to/aeronmd --java /path/to/jdk/bin/java \
  --jar /path/to/aeron-all-1.54.3.jar
```

The stock `aeron-rs` 0.1.8 release panicked during CnC attach on ARM64 macOS with both drivers. The drivers use a fixed 64-byte layout, giving a 768-byte ring trailer. The candidate derives that trailer from its cache-line dependency's 32-byte ARM64 constant and subtracts 384 bytes instead. It sees capacity 1,048,960 (1 MiB plus 384) and rejects it as non-power-of-two. [Candidate ring layout](https://github.com/UnitedTraders/aeron-rs/blob/7a384d2de50ba040a05756655ab6053c41b54e8b/src/concurrent/ring_buffer.rs) · [Pinned C ring layout](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-client/src/main/c/concurrent/aeron_rb.h)

A temporary diagnostic build set `CACHE_LINE_LENGTH = 64` in the candidate's `src/utils/misc.rs`. With that one change, ordinary publication and receipt over IPC and UDP passed with each driver, reaching publication position 64. This experiment leaves the remaining shared-memory layouts, shutdown behavior, Linux x86_64, and native frame-level replay unverified. The diagnostic client still lacks raw block and padding publication. Production code has no dependency on it. The checked replay interface and deterministic adapter tests are in the archive crate.

## M2 storage verification

The Unix storage owner implements the modern checksum-free catalog and segment format, a colocated mark file, stopped recording readers and basic recovery. The catalog maintains descriptor offsets and reads entries on demand. Records can grow the catalog within the configured limit. Segment writes are positional and preserve aligned Aeron data and reserved values. Padding writes just its header and advances the complete logical length. The stopped reader takes a caller-owned buffer and returns a borrowed frame.

| Scenario | Result on ARM64 macOS with Aeron 1.54.3 and JDK 25 |
| --- | --- |
| Java creates and records, Rust opens and reads, Rust appends another recording, Java reopens and replays | Pass. Both assign the next recording identifier, and Java can also append after the Rust writer closes. |
| Rust creates a fresh archive and Java replays the recording | Pass. Exact payload, reserved value and stop/replay position. |
| Java and Rust each attempt to open a directory with a stable live owner from the other runtime | Pass. Each rejects the active mark. |
| Kill the Rust process after a frame write and before recording stop, wait for the mark to expire, recover in Rust and replay in Java | Pass. Recovery preserves the frame and persists the recovered stop position. |
| Catalog and segment failure cases | Rust tests cover interrupted ID reservation, capacity limits, invalid catalog lengths, short physical tails, suspected torn page straddles, and a failing rollover file creation. |

Run from the repository root with the same pinned Aeron JAR used for M1.

```sh
cargo test --workspace --locked --offline
cargo build -p aerolith-archive --example storage_handoff --locked --offline
python3 tools/reference/storage_handoff.py \
  --rust target/debug/examples/storage_handoff \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar
```

Catalog sync uses the configured data or data-and-metadata flush at each publication boundary. At nonzero segment sync levels the owner forces a completed block and synchronizes new segment files and directory entries before reporting progress. A failed rollover reports an error and leaves the recording unfinished for recovery. The process-kill test demonstrates restart after abrupt process exit. Power-loss durability remains unverified.

Use a colocated mark and a checksum-free source archive. The checksum mode is configuration and is not encoded as a catalog flag. A nonzero descriptor checksum causes open to fail. M2 rejects legacy mark/catalog formats, split mark directories, and catalog descriptors larger than 1 MiB. Reopening a suspect page-straddling tail fails conservatively. Offline repair, checksummed storage, archive history edits, and active-reader coordination remain open. Coordinate fresh startup externally when switching runtimes. The tested cross-runtime check covers an existing live heartbeat, while Rust-to-Rust ownership also has an advisory file lock.

## M3 recording verification

On ARM64 macOS, the unmodified Java Archive client passed recording integration with the pinned Java and C Media Drivers through the experimental native Rust adapter. The service uses one owner thread and the same archive core exercised by the deterministic adapter. The native binary links Rust client code and relies on an external driver process.

| Scenario | Observed result |
| --- | --- |
| IPC control connect, archive identity, start and stop requests | Pass. Includes start variants, stop by subscription or URI, and correlated duplicate-start and unknown-recording errors. |
| IPC, UDP remote-source and local UDP spy data paths | Pass. UDP used loopback. Three concurrent subscriptions recorded four images with distinct catalog IDs. |
| Type-100 counters, START/STOP signals and recording positions | Pass. The Java client discovered the counters and matched the stored progress and stop positions. |
| Late join, live segment rollover and automatic stop | Pass. The fixture records across position 65,536 and verifies both files, the sparse prefix, and final position 65,600. |
| Response backpressure and storage rejection | Deterministic adapter tests pass. A failed offer preserves the response, and a rejected frame advances neither subscriber nor recording position. |

Build the standalone adapter with the SHA-256 verified `aeron-rs` 0.1.8 source package. The patch fixes ARM64 CnC padding, handles newer driver replies addressed to other clients, adds owner-scoped block polling with commit on success, and exposes recording counter updates and registration cancellation. The adapter checks CnC protocol version 0.2.0. It has no dependency on Aeron C libraries.

```sh
python3 tools/native-recording/build.py /path/to/aeron-rs-0.1.8.crate
cargo build -p aerolith-archive --example storage_handoff --locked
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/recording_interop.py \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --aeronmd /path/to/aeronmd --recorder tools/native-recording/target/debug/aerolith-native-recording \
  --reader target/debug/examples/storage_handoff
```

The M3 control subset is for trusted callers. Authentication, authorization, separate recording-event publications, channel option parity, extension, and additional runtime modes remain open. The experimental adapter's unsafe dependency, driver fault handling, Linux and multi-host execution still require qualification.

## M4 replay verification

The unmodified Java Archive client passed the replay cases below through the experimental Rust adapter, with both pinned Aeron 1.54.3 Media Drivers on ARM64 macOS. The Rust service and client adapter use an external driver process. The native adapter binary links system libraries only.

| Scenario | Observed result |
| --- | --- |
| Finite IPC and snapshot UDP loopback replay | Two concurrent replays preserve payload and positions. The IPC replay starts in the second term. UDP replays across the boundary. An aligned offset inside a frame returns `INVALID_POSITION`. |
| Counter-bounded replay | Raising the actual Media Driver counter releases the next frame. Deterministic tests cover a partial frame bound and rejection of a recycled counter identity. |
| Active follow and exact frame data | Follow starts while the recording is empty. After source padding and rotation it preserves payload, reserved values, fragment flags and positions. Replay reports EOS at the final recording position. |
| Cancellation and backpressure | A cancelled image closes while another replay continues. Repeated stop succeeds. A slow IPC consumer fills the publication window, then drains 256 ordered frames at exact positions. Deterministic failed offers retry the same bytes and position. |

Follow the M3 build steps, then exercise recording and replay together.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/recording_interop.py --replay \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --aeronmd /path/to/aeronmd --recorder tools/native-recording/target/debug/aerolith-native-recording \
  --reader target/debug/examples/storage_handoff
```

M4 uses checksum-free storage and publishes one frame per replay per duty cycle. Replay tokens and response-mode channels remain M5. Extension handoff, checksums, replay merge, replication, sustained slow-consumer and recycled-counter stress, Linux, and multi-host operation remain open. Throughput and tail latency are unmeasured. [Pinned ReplaySession](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/ReplaySession.java) · [Pinned CreateReplayPublicationSession](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/CreateReplayPublicationSession.java)

## M5 control verification

The control service and caller-driven Rust client use the same pinned SBE
schema. Verified on ARM64 macOS with Aeron 1.54.3 and JDK 25.

| Direction | Observed result |
| --- | --- |
| Java client → Rust service with Java and C Media Drivers | IPC response-mode control and replay, exact descriptor and subscription listing, URI filtering and short-list termination. The security fixture accepts a challenge, rejects bad credentials and returns `UNAUTHORISED_ACTION` for denied recording. |
| C client → Rust service with Java and C Media Drivers | IPC connect and close, recording descriptor and exact stop-position query. The fixture links the pinned C Archive client as a separate test process. |
| Rust client → Java Archive and Rust service | IPC connect, correlated descriptor and subscription listings, recording subscription start/stop, finite replay and explicit session close. Java Archive challenges the Rust client before accepting the session. |
| Deterministic Rust service | A stalled response releases the only control slot after timeout. A listing keeps its slot through backpressure. Identity stop, last matching recording, and authentication error ordering pass. |

Java's descriptor response can include alignment bytes from the stored catalog
body. The Rust client accepts that padding within the supported catalog alignment
range for recording descriptors. Other current-version message types retain
strict framing. The client allows one command at a time, streams listing events
and delivers recording signals independently of command correlation. A timeout
after an offer leaves a mutation's outcome uncertain.

Build the standalone adapter as in M3, then run the following fixture. To include
the C client, build the upstream Aeron C Archive API for the pinned commit and
compile `tools/reference/control_client.c` against its C client and Archive C
client headers and libraries. Pass the executable through `--c-client`.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/recording_interop.py --control --replay \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --aeronmd /path/to/aeronmd --recorder tools/native-recording/target/debug/aerolith-native-recording \
  --reader target/debug/examples/storage_handoff --c-client /path/to/control-client
```

The adapter is experimental. M5 uses one configured request channel, an 8 KiB
control message limit and a 480-byte native adapter URI limit. It qualifies IPC
response-mode replay with the Java client and fixed replay channels with the Rust
client. Dynamic UDP response endpoints, simultaneous local and remote request
subscriptions, control-session counters, longer and older-peer qualification,
and Rust-client response-mode replay remain open. M6 adds catalog channel updates. See the [feature matrix](feature-parity.md) and
[test mappings](test-parity.md).

## M6 storage management verification

The initial M6 slice keeps the modern checksum-free Aeron catalog and segment
layouts. The pinned Java Archive and Aerolith opened the same directory on ARM64
macOS. Each restored a sparse prefix the other detached. After Rust truncated
the stopped recording, Java replayed both retained frames with the original
payload, reserved value and positions. Java deleted the detached prefix and
opened the archive again after Rust purged the remaining recording. The Java
client also verified rejection of a purge with a pending replay, rejection of
a detach across its cursor, truncation error codes and the correlated DELETE
signal from the Rust service.

Truncate, detach, attach, delete-detached, prefix purge and whole-recording
purge are available through the Rust storage API and Archive control protocol.
Storage operations are synchronous and can block the service duty cycle.
Truncate leaves the stop timestamp intact. Detach retains the ordinary
`<recordingId>-<segmentBasePosition>.rec` names. The catalog publishes the
new visible range before bytes are discarded. Retrying truncate at its new stop
or whole-recording purge can complete interrupted physical cleanup. Startup resolves staged prefix and recording purges against the committed catalog.
Earlier detached history stays outside the staged set for prefix purge.

The offline tool provides read-only `list` and `verify` for a quiescent
directory. `verify` checks each frame in the committed visible range of a
stopped recording. The explicit `recover` command claims the directory
and finalizes unfinished recordings when the physical tail is unambiguous.
The process-kill fixture recovers with this command, verifies the final frame
offline, and replays it with Java. A gap between visible segments or a suspected torn page-straddling frame
requires offline investigation. Coordinate Java startup externally while using
the tool.

```sh
cargo build -p aerolith-archive --bin aerolith-archive-tool --example storage_handoff --locked
target/debug/aerolith-archive-tool list /path/to/archive
target/debug/aerolith-archive-tool verify /path/to/archive 0
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/history_interop.py \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --native tools/native-recording/target/debug/aerolith-native-recording \
  --storage target/debug/examples/storage_handoff --tool target/debug/aerolith-archive-tool
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/storage_handoff.py   --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar   --rust target/debug/examples/storage_handoff --archive-tool target/debug/aerolith-archive-tool
```

The completion harness adds these handoffs with Aeron 1.54.3 and JDK 25 on
ARM64 macOS.

| Scenario | Verified outcome |
| --- | --- |
| CRC-32 and CRC-32C | Rust reads Java catalog and segment CRCs, extends at the exact stop, updates the channel and replays. Java opens and replays the result. |
| Checksummed repair | The tool reports a corrupted data frame, verifies the retained prefix and clears the suffix at an explicit cut. Java replays the retained data. |
| Cross-recording migration | Java control invokes migration in Rust. The source range becomes empty. Java replays and extends the destination, and Rust verifies the Java extension. |
| Major-2 conversion | Rust converts a fixed-entry 2.1 fixture to a new directory. Java replays the result. The source archive stays available. |

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/storage_completion.py   --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar   --native tools/native-recording/target/debug/aerolith-native-recording   --tool target/debug/aerolith-archive-tool

target/debug/aerolith-archive-tool --checksum crc32c verify /path/to/archive 0
target/debug/aerolith-archive-tool --checksum crc32c repair-tail /path/to/archive 0 65536
target/debug/aerolith-archive-tool --checksum crc32c repair-unfinished /path/to/archive
target/debug/aerolith-archive-tool upgrade-v2 /path/to/legacy /path/to/new-archive
```

Select the matching checksum explicitly. The Rust config uses one algorithm
for catalog records and segments. The native adapter accepts
`AEROLITH_CHECKSUM=crc32` or `crc32c`. Checksum-free archives support structural
verification. Stopped-recording repair requires an operator-selected cut.
Unfinished checksummed repair can discard a checksum-invalid final frame
after validating the retained data and confirming a zero suffix. Ambiguous
checksum-free tails remain subject to conservative recovery.

Migration and staged purge require same-filesystem hard links. Catalog
replacements and segment staging use temporary files and links with ordinary
Aeron bytes. If Rust is interrupted during staging, run Rust recovery before
handing the directory to Java. Major-0 and major-1 upgrades, custom checksum
algorithms, asymmetric checksum configuration and power-loss qualification
remain outside the verified scope. [Pinned ArchiveConductor](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/ArchiveConductor.java) · [Pinned Catalog](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/Catalog.java) · [Pinned ArchiveMigration_2_3](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/ArchiveMigration_2_3.java)

## M7 replication verification

The destination uses the replaceable transport for its source Archive client,
writes the existing storage format, and provides a type-100 recording counter.
The pinned reference is Aeron 1.54.3 at `eb673942a2e9f8e24978be56c38357b41f2c250f`.

| Direction or scenario | Observed result on ARM64 macOS with the pinned Java Media Driver |
| --- | --- |
| Java Archive to Rust Archive | Stopped and bounded replication retained payloads, reserved values, and start and stop positions. The same destination ID resumed from a partial stop. An interior frame bound returned an error and preserved the preceding complete frames. |
| Rust Archive to Java Archive | The unmodified Java service replicated and replayed the stopped Rust source with exact frame positions and contents. |
| Concurrent live replicas | Three sessions began at an empty live tail. One was cancelled, one completed at its bound, and one confirmed the final source stop before sending SYNC. |
| Tagged and response-mode replication | Tagged replication resolved a wildcard UDP port. Response-mode replication used a replay token and receiver-associated UDP control publication. Both produced a complete recording across a term boundary. |
| Live replication merge | An MDC recording sent EXTEND, MERGE and REPLICATE_END. The same target accepted further live frames and Java replayed the complete stream with exact positions and reserved values. |
| Replay merge | The Rust client caught up from a nonzero position over a wildcard replay destination, joined live, and delivered new publication data. |
| Persistent subscription | The Rust client retried a disconnected factory, redelivered a declined block, and reached the stopped tail. Another client lost a live image, resumed the same recording after Java extended it with a new publication, and rejoined live at the accepted cursor with a fresh dynamic receive port. |
| Correlated errors and cleanup | An unknown source produced a replication-ID-correlated error followed by REPLICATE_END. Cancellation finalized the written prefix. |

Run with the native adapter built from the pinned source package.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/replication_interop.py \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --native tools/native-recording/target/debug/aerolith-native-recording
```

Continuing replication requires matching recording geometry and an in-range
destination stop. Each replication owns its remote client and shares the
recording-writer budget. The default concurrent replication limit is four.
After a replication interruption the owner can explicitly resume the same
target. Client subscription recovery retries connection and image loss at the
last accepted block boundary. The subscriber delivers raw aligned Aeron
blocks. The caller assembles fragmented messages and saves durable cursors.

M7 covers the paths above. Shared tagged followers, independent authenticated
replication, broad multi-host coverage and replication of checksummed directories remain unqualified. Persistent
delivery from an unspecified live position, Java/C-equivalent listeners
and counters, and fixed live-port reuse after a publication restart remain
outside the verified scope. [Pinned ReplicationSession](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/ReplicationSession.java) · [Pinned ReplayMerge](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/client/ReplayMerge.java) · [Pinned PersistentSubscription](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/client/PersistentSubscription.java)

## M8 platform and network matrix

All 39 locked workspace tests passed with Rust 1.92 on Linux x86_64 and
ARM64. The x86_64 run used Docker emulation on an ARM64 host. The Linux
x86_64 and macOS ARM64 native adapters passed the M7 replication and
subscription fixtures with both pinned Media Drivers. The Linux ARM64 native
adapter passed the same fixtures with the Java Media Driver. On macOS, Java and
C client fixtures also passed against the Rust service with both drivers.

Stopped, bounded and resumed Java-to-Rust replication also passed across a Docker
bridge with separate Linux x86_64 network namespaces, Media Drivers and
archive directories. UDP carried the source request, the source response and
the replication stream. Continuation reused the same destination recording ID. A Java client on the destination checked lifecycle
signals, exact start and stop positions, payloads, and reserved values through
local replay. This covers separate network endpoints on one physical host.
Separate physical machines, other Aeron versions, and live recovery across
hosts remain unqualified.

```sh
docker run --rm --platform linux/amd64 -v "$PWD:/workspace:ro" -w /workspace \
  rust:1.92-bookworm cargo test --locked --workspace --target-dir /tmp/aerolith-target
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/replication_network.py \
  --platform linux/amd64 --image eclipse-temurin:25-jdk \
  --jdk /path/to/jdk --jar /path/to/aeron-all-1.54.3.jar \
  --native /path/to/linux/aerolith-native-recording
```

Build the isolated native adapter on Linux with the pinned client package and
Python supporting the tar data filter. Use a binary matching the container platform.
For local interoperability, `replication_interop.py` accepts
`--c-driver /path/to/aeronmd` to select the pinned C driver in both Archive
directions. Both driver variants use the Java Archive as the reference server.
