# Implementation roadmap

The maintainer approved the M0 direction with a replaceable transport from the first implementation. M1 codecs, M2 storage, M3 recording and M4 replay are verified for their documented scopes. Production transport qualification remains open.

| Milestone | Scope and dependencies | Exit evidence |
| --- | --- | --- |
| M0 | Pin upstreams, inventory behaviors and tests, design architecture and transport fallback, document licensing and performance method | Review [architecture](architecture.md), [evidence](upstream-analysis.md), [compatibility](compatibility.md) and [ADRs](adr/README.md). |
| M1 | Checked SBE and disk frame foundations. Define the Archive-owned replay publication interface, test it with a deterministic adapter, and qualify a native candidate for that interface. Establish the JVM and C reference harness. | Deterministic generation, Java/C golden bytes, property and fuzz corpus. Deterministic replay contract passes. Stock candidate fails CnC attach on macOS ARM64. A diagnostic patch passes ordinary IPC/UDP. Raw replay adapter and shared native contract checks remain open. See [M1 reference verification](compatibility.md#m1-reference-verification). |
| M2 | Implemented catalog, segment I/O, stopped readers and mark ownership for modern checksum-free directories. | Java↔Rust handoff, replay, active-owner checks, process-kill recovery, and injected rollover and catalog boundary cases pass on ARM64 macOS. See [M2 storage verification](compatibility.md#m2-storage-verification). |
| M3 | Caller-driven recording service with replaceable transport, a recording control subset, image block polling and type-100 recording counters. | Pinned Java client passes IPC, UDP and spy recording, multiple images, rollover and auto-stop against both pinned drivers with the experimental native adapter. Deterministic tests verify backpressure and a rejected block. See [M3 verification](compatibility.md#m3-recording-verification). |
| M4 | Finite, snapshot, counter-bounded and active replay, cancellation and backpressure. | Unmodified Java Archive client passes with both pinned drivers on ARM64 macOS, including flow-control pause and resume. Positions, padding and fragments pass. Counter reuse passes under deterministic injection. Wider qualification remains open. See [M4 replay verification](compatibility.md#m4-replay-verification). |
| M5 | Full control lifecycle and Rust client, including authentication, authorization, listing, errors, response channels and asynchronous polling. Build on minimal control from M3/M4. | Java and C clients ↔ applicable Rust interfaces with golden/differential results, capacity and timeout behavior. |
| M6 | Storage management, history edits, offline tooling, repair and supported version migration. Depends on M2–M5. | Mutual directory handoffs after each supported operation, failure/restart idempotence, no access to invalid ranges. |
| M7 | Bounded/live replication, replay merge and persistent subscription. Depends on M4–M6. | Bidirectional Java/Rust replication with failure and signal parity, client merge scenarios, mixed-version limits documented. |
| M8 | Expand upstream test parity, validate platform and version matrix, stress and safety tools. | Publish capability-specific pass/fail evidence. Run unmodified Java/C scenarios where possible and explain each excluded or adapted test. |
| M9 | Benchmark and optimize matched services and client paths. Measure earlier slices before optimizing. | Reproduction scripts and raw data, Linux x86_64 baselines, resource and durability checks. |
| M10 | Rustdoc, working examples, MSRV and platform policy, distribution checks and release hardening. | CI gates, license/dependency audits, SemVer/public API review, README, CHANGELOG, CONTRIBUTING, SECURITY and package dry-run. Publish only with approval. |

Keep each milestone change reviewable. Start from upstream citations and exact tests, land a small working slice, run normal entry points, update both matrices and record outstanding limitations. Re-check the sparse crate index before choosing a name. On Dec 9, 2026, the public index returned 404 for `aerolith`, `aerolith-archive` and `aeron-archive`. This is a point-in-time check. Prefer `aerolith-archive` as a descriptive candidate that avoids suggesting an official Aeron project. Verify repository licensing and MSRV before first packaging.

M0 checked the inventories and source references against local pinned checkouts. Runtime interop, crash scenarios and throughput are future gates. The M0 host had no Java runtime available for an upstream execution baseline.

## Accepted direction and open implementation choices

- Adopt 1.54.3 for the first wire, storage and driver reference. Older releases require their own test matrix.
- Keep the external upstream driver and scope native client work as a gated prerequisite. Make the adapter replaceable when constructing an Archive, starting in M1. An unsupported driver ABI blocks the first end-to-end milestone. Pure format and reference-harness work can proceed independently after M1 authorization.
- Start with one public archive library and a narrowly scoped internal codec crate. Prefer positional storage I/O until measurements and correctness justify mapping.
- Decide how upstream-style embedded driver launch should be delivered after driver/client ownership is verified. In-process archive embedding and driver deployment are separate capabilities.
