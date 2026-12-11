# Implementation roadmap

The maintainer approved the M0 direction with a replaceable transport from the first implementation. M1 codecs, M2 storage, M3 recording, M4 replay and M5 control are verified for their documented scopes. Production transport qualification remains open.

| Milestone | Scope and dependencies | Exit evidence |
| --- | --- | --- |
| M0 | Pin upstreams, inventory behaviors and tests, design architecture and transport fallback, document licensing and performance method | Review [architecture](architecture.md), [evidence](upstream-analysis.md), [compatibility](compatibility.md) and [ADRs](adr/README.md). |
| M1 | Checked SBE and disk frame foundations. Define the Archive-owned replay publication interface, test it with a deterministic adapter, and qualify a native candidate for that interface. Establish the JVM and C reference harness. | Deterministic generation, Java/C golden bytes, property and fuzz corpus. Deterministic replay contract passes. Stock candidate fails CnC attach on macOS ARM64. A diagnostic patch passes ordinary IPC/UDP. Raw replay adapter and shared native contract checks remain open. See [M1 reference verification](compatibility.md#m1-reference-verification). |
| M2 | Implemented catalog, segment I/O, stopped readers and mark ownership for modern checksum-free directories. | Java↔Rust handoff, replay, active-owner checks, process-kill recovery, and injected rollover and catalog boundary cases pass on ARM64 macOS. See [M2 storage verification](compatibility.md#m2-storage-verification). |
| M3 | Caller-driven recording service with replaceable transport, a recording control subset, image block polling and type-100 recording counters. | Pinned Java client passes IPC, UDP and spy recording, multiple images, rollover and auto-stop against both pinned drivers with the experimental native adapter. Deterministic tests verify backpressure and a rejected block. See [M3 verification](compatibility.md#m3-recording-verification). |
| M4 | Finite, snapshot, counter-bounded and active replay, cancellation and backpressure. | Unmodified Java Archive client passes with both pinned drivers on ARM64 macOS, including flow-control pause and resume. Positions, padding and fragments pass. Counter reuse passes under deterministic injection. Wider qualification remains open. See [M4 replay verification](compatibility.md#m4-replay-verification). |
| M5 | Control lifecycle, challenge authentication and authorization, descriptor and subscription queries, IPC response-mode replay, and a caller-driven Rust client. | Java and C clients interoperate with Rust on both pinned drivers. The Rust client connects, lists and replays against Java Archive. Broader control and platform parity remain open. See [M5 control verification](compatibility.md#m5-control-verification). |
| M6 | Storage management, history edits, offline inspection and repair, and legacy major-2 catalog conversion. | Complete for the documented compatibility scope. Java directory handoffs cover history edits, migration, extension, channel changes and CRC-32/CRC-32C. Restart resolves staged segment changes against committed catalog ranges. See [M6 verification](compatibility.md#m6-storage-management-verification). |
| M7 | Bounded/live replication, replay merge and persistent subscription. Depends on M4–M6. | Complete for the documented loopback scope. Pinned Java/Rust verification covers stopped replication in both directions and bounded, cancelled, resumed, live-follow, tagged, response-mode and live-merge replication into Rust. Rust client verifies replay merge and persistent recovery after a live publisher restart. See [M7 replication verification](compatibility.md#m7-replication-verification). |
| M8 | Expand upstream test parity, validate platform and version matrix, stress and safety tools. | In progress. The maintainer accepted the current evidence for starting M9. Separate physical hosts, cross-host live recovery, additional Aeron versions, unmapped upstream scenarios, and broader stress and safety-tool runs remain open. Linux x86_64 and ARM64 workspace suites pass. Java/C driver and separate-network interoperability results are recorded in [compatibility](compatibility.md#m8-platform-and-network-matrix). Original upstream baselines and remaining unmapped scenarios are tracked in [test parity](test-parity.md#m8-verification). |
| M9 | Benchmark and optimize matched services and client paths. Measure earlier slices before optimizing. | In progress. Storage append microbenchmark and matched Java/Rust IPC throughput on hosted Linux x86_64 are recorded. Dedicated-host and UDP runs, client-only comparisons, latency, resource measurements, and durability checks remain open. See [benchmark methodology](benchmarking.md). |
| M10 | MVP source handoff. | Quickstart, pinned build and interoperability instructions, security reporting, and Linux CI at the declared MSRV. Publication readiness remains open. |

Keep each milestone change reviewable. Start from upstream citations and exact tests, land a small working slice, run normal entry points, update both matrices and record outstanding limitations. Re-check the sparse crate index before choosing a name. On Dec 9, 2026, the public index returned 404 for `aerolith`, `aerolith-archive` and `aeron-archive`. This is a point-in-time check. Prefer `aerolith-archive` as a descriptive candidate that avoids suggesting an official Aeron project. Verify license and notice inclusion and the MSRV before first packaging.

M0 checked the inventories and source references against local pinned checkouts. Runtime interop, crash scenarios and throughput are future gates. The M0 host had no Java runtime available for an upstream execution baseline.

## Accepted direction and open implementation choices

- Adopt 1.54.3 for the first wire, storage and driver reference. Older releases require their own test matrix.
- Keep the external upstream driver and scope native client work as a gated prerequisite. Make the adapter replaceable when constructing an Archive, starting in M1. An unsupported driver ABI blocks the first end-to-end milestone. Pure format and reference-harness work can proceed independently after M1 authorization.
- Start with one public archive library and a narrowly scoped internal codec crate. Prefer positional storage I/O until measurements and correctness justify mapping.
- Decide how upstream-style embedded driver launch should be delivered after driver/client ownership is verified. In-process archive embedding and driver deployment are separate capabilities.

## Next roadmap

- **M8 qualification.** Run on separate physical hosts and verify cross-host
  live recovery. Expand platform and version coverage and port the unmapped
  upstream scenarios. Add prolonged load, fault-injection, and safety-tool
  coverage. Keep the current pinned platform and test results as the baseline.
- **M9 large-message replay.** Profile the 64 KiB IPC replay workload before
  changing it. In the five-trial x86_64 confirmation Rust replayed around
  511–517 MiB/s and Java around 3,199–3,239 MiB/s. Isolate file reads, replay
  frame transfer, and driver and client work. Compare changes with the same
  benchmark and preserve positions, payloads, reserved values, and backpressure
  behavior. Dedicated hardware, UDP, latency, resource, durability and
  client-only comparisons remain open. [Benchmark results](benchmarking.md#linux-x86_64-results)
- **Release preparation.** Aerolith is Apache-2.0 and records upstream attribution
  in the root NOTICE. Verify that distribution artifacts include applicable
  notices, review the public API and SemVer policy, complete rustdoc and examples, add
  release and contribution documentation, audit dependencies, and dry-run
  packaging. Releases and crate publication require maintainer approval.
