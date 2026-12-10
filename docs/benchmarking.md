# Benchmark methodology

M9 starts with an isolated Rust storage workload. Matched Archive service and client baselines are pending. The initial reference is Linux x86_64 with production-like local storage and a second host for UDP workloads. Choose and disclose a filesystem and drive model before publishing. Record the actual archive and driver versions for every run.

| Comparison | Reference | Free variable and measurement |
| --- | --- | --- |
| Archive service | Java Archive 1.54.3 versus Rust Archive, same upstream client and driver | Server implementation, recording and replay throughput, request latency and resource costs |
| Client overhead | Java/C Archive clients, pinned rusteron and Rust client against the same Java server; direct C for wrapping overhead | Client encoding, callback/poll cost, allocations, control latency |
| Transport floor | Upstream samples or harness with matched payloads and no archive I/O | Driver/client transport capacity, backpressure and latency |
| Storage floor | Identical frame batches and sync pattern to the same filesystem | Write/read/force timing, rollover, catalog/recovery and allocation costs |
| Regression | Previous Rust release or pinned commits with the same harness | Comparable workload deltas and run-to-run uncertainty |

Aeron C supplies a driver and Archive client. Its client results and rusteron's C-backed client results describe the client paths. If a run uses that C driver with the Java Archive, report server, client and driver separately. Use one reference driver implementation per server comparison and run a separate Java/C driver comparison.

## Workloads and measurement

- Record and replay 32 B, 64 B, 256 B, 1 KiB, 4 KiB and 64 KiB payloads. Exercise single and multiple streams, fragmentation, IPC, UDP loopback and UDP across hosts. Record rates below saturation, near saturation and under sustained backpressure. Check full payload and position counts outside the timed loop.
- Measure simultaneous recording/replay, live follow, control connect/start/stop/list, cold and warm catalog startup and recovery, bounded and live replication, rollover and sync levels 0–2 with valid catalog/segment combinations. Keep cold-cache and warm-cache data separate. State whether cold means cold process, OS page cache, or storage device cache, and show how it was obtained.
- Report msg/s and payload and frame bytes/s, p50/p95/p99/p99.9, measured counts and sample duration, steady/peak RSS and allocation counts, CPU time and utilization per process/thread where possible. Track bytes written, sync counts, backpressure, retry counts, misses and dropped samples. Measure a recording position acknowledgement as its own latency definition. Call it durable only under the verified sync contract.
- Use isolated Criterion benchmarks or equivalent for Rust codecs, catalog, frame scanning and owned I/O. Use dedicated processes for end-to-end experiments. Measure queueing under a scheduled offered load from intended send time or report both intended-time and observed-time distributions. Publish offered and accepted rates and dropped late work. Use one-way timestamps only with measured clock synchronization or same-clock endpoints.
- Fix CPU affinity, SMT/NUMA placement, power settings, compiler/JVM flags and I/O topology. Match payload, segment size, MTU, term and socket buffers, idle strategies, thread modes, storage device and durability. Warm up each JVM to steady conditions. Repeat runs with alternating ordering and identical-binary controls to establish the noise floor. Profile allocations separately if measurement overhead changes results.
- For each result preserve pinned harness/scripts, config, command lines, hardware, OS/filesystem and compiler details, log/histogram data, warm-up and duration, run order and repetitions. Set regression thresholds from measured variability and agreed workload goals.

## Reference workload inventory

- Aeron 1.54.3 includes `EmbeddedRecordingThroughput` and `EmbeddedReplayThroughput`. Retain their throughput and counter instrumentation as a starting point and run a controlled external-driver comparison for the server claim. [Pinned Archive samples](https://github.com/aeron-io/aeron/tree/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/main/java/io/aeron/samples/archive)
- Aeron benchmark repository `bbbe306e178812b6510df3ae326e2c4150ec8aca` includes `ArchiveNode`, `ReplayNode`, `LiveReplayMessageTransceiver`, and remote live replay scripts. Check its Aeron dependency against the compatibility pin before comparing. [Pinned benchmark sources](https://github.com/aeron-io/benchmarks/tree/bbbe306e178812b6510df3ae326e2c4150ec8aca)
- rusteron Git `1061439879e690e51dfbf68fc82fe9f7f446c6dd` includes archive-on-disk and under-load benchmark methodology and reported runs from other environments. Use the pinned checkout for matched conditions and inspect which timestamp points and service binaries its harness uses. The older audited crate artifact is a separate version. [Pinned rusteron methodology](https://github.com/gsrxyz/rusteron/blob/1061439879e690e51dfbf68fc82fe9f7f446c6dd/BENCHMARKS.md)

## Rust storage append baseline

Build the isolated example in release mode and give each run a fresh
subdirectory on the filesystem under test.

```sh
cargo build --locked --release -p aerolith-archive --example storage_baseline
benchmark_dir=$(mktemp -d)
target/release/examples/storage_baseline "$benchmark_dir/async" 256 4096 none
target/release/examples/storage_baseline "$benchmark_dir/sync" 256 4096 data
```

The example writes one complete frame per append with a 64 KiB term, 1 MiB
segments, 8 KiB MTU, and checksums disabled. It checks append positions,
replays the complete recording and verifies payloads and sequence values
after the timed phase. Total elapsed time includes frame preparation, term
padding and any segment rollover. The sampled distribution times data
appends, which may include segment allocation at rollover. Stop, replay
verification and sorting occur outside the timed phase. Each run emits CSV
with elapsed time, message and payload rates, logical frame bytes including
padding, and p50/p95/p99/p99.9 append latency in nanoseconds.

The workload uses a single caller issuing appends as fast as they complete.
It measures synchronous call latency with timer overhead and filesystem
caching under the selected policy. Queueing latency, reference Archive performance and power-loss durability
require separate experiments. Use fresh directories
and repeat both modes in alternating order before deriving thresholds.

### Initial smoke run

One run per mode on an Apple M4 with 24 GB RAM, macOS 26.5 (25F71),
APFS, and Rust 1.92.0 release defaults. The storage implementation is from
`fc1e702`. Both runs used a new directory and 4,096 frames with 256-byte
payloads. Run order was `None` then `Data`. Cache state, CPU affinity and
power settings were uncontrolled. This is a check of the harness and its
output. The performance reference is native Linux x86_64.

```csv
payload_bytes,messages,logical_frame_bytes,sync,elapsed_ns,messages_per_sec,payload_bytes_per_sec,p50_append_ns,p95_append_ns,p99_append_ns,p999_append_ns
256,4096,1182528,None,3268458,1253190,320816728,542,1375,2875,6042
256,4096,1182528,Data,16398914208,250,63942,3998334,4128417,4195500,5264500
```

## Matched IPC Archive throughput

`tools/reference/benchmark_archive.py` runs the same Java client against
pinned Java Archive and the release Rust adapter. Each arm starts a fresh
pinned Java Media Driver in shared mode, uses IPC with a 1 MiB term and a
1,408-byte MTU, and writes to a fresh archive with 1 MiB segments and no
checksums. Catalog and segment sync both use level 0 or both use level 1.
The archives use a single duty cycle and request a 50 µs idle sleep.
Scheduling, batching, and file sync frequency are properties of each
implementation. Matching sync levels does not establish equal durability
latency or identical syscall counts.

Each arm warms up with 512 messages per payload size and measures 1,024
messages. Trial order alternates between Java-first and Rust-first. The
recording timer starts before the first offer and ends when the type-100
recording counter reaches the last publication position. Replay timing
starts once the replay subscription connects and ends when the client
receives all assembled messages. The fixture checks sequence, payload
length, a payload sentinel and final position, including for fragmented
messages. It records publisher backpressure returns. Setup, stop, purge and
JVM initialization are outside the timed phases.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/reference/benchmark_archive.py \\
  --jdk /path/to/jdk-25 --jar /path/to/aeron-all-1.54.3.jar \\
  --native /path/to/release/aerolith-native-recording --scratch /path/to/filesystem
```

These short trials establish a first throughput baseline. They leave
open-loop and tail latency, allocations, CPU utilization, multi-stream
workloads, and same-server comparisons with the C and rusteron clients
for later measurements.
