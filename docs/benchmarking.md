# Benchmark methodology

M0 inspected the reference workloads. Baselines and Rust results are pending. The initial reference is Linux x86_64 with production-like local storage and a second host for UDP workloads. Choose and disclose a filesystem and drive model before publishing. Record the actual archive and driver versions for every run.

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
