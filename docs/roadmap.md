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

Keep each milestone change reviewable. Start from upstream citations and exact tests, land a small working slice, run normal entry points, update both matrices and record outstanding limitations. Track the publication gates in the [crates.io release checklist](#cratesio-release-checklist).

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
- **Release preparation.** Follow the [crates.io release checklist](#cratesio-release-checklist).
  Releases and crate publication require maintainer approval.

## crates.io release checklist

First release candidates are `aerolith-codec 0.1.0` and
`aerolith-archive 0.1.0`. Both manifests restrict publication to crates.io.
The native adapter, native probe and fuzz harness are outside these packages.
An unpublished adapter is required for the repository's standalone Media
Driver example. The shipped embedded example uses the archive crate alone.

### Verified as of December 11, 2026

- [x] Both manifests resolve to Apache-2.0 with description, repository and
  Rust 1.92 metadata.
- [x] Offline Cargo packaging built and verified both `.crate` archives.
  The archive dry run resolved the codec tarball through a temporary local
  registry. Both packages contain byte-for-byte `LICENSE` and `NOTICE`.
  The codec package also contains both pinned schemas and `schema/LICENSE`.
- [x] The workspace dependency tree contains only the two first-party crates.
  Cargo normalizes the archive's path dependency to a registry requirement
  for `aerolith-codec` version `0.1.0`.
- [x] Linux Rust 1.92 CI passed format, Clippy, tests and storage inspection at
  the packaging commit. Local rustdoc built with warnings denied.
  [CI evidence](https://github.com/hanar3/aerolith/actions/runs/48789521578)
- [x] The public sparse index returned HTTP 404 for both crate names on this
  date. This check does not reserve the names. Recheck immediately before
  release. [Archive index entry](https://index.crates.io/ae/ro/aerolith-archive) · [Codec index entry](https://index.crates.io/ae/ro/aerolith-codec)

### Before opening publication

- [x] Scope the first release to the two 0.1.0 workspace crates and the
  documented MVP. The tools and fuzz harness stay unpublished. The maintainer
  authorized publication once the pre-publication checks are complete.
- [x] The maintainer confirmed crates.io owner `hanar3` and authorized
  both first-time uploads. The registry recognized the Cargo credential.
  Crate names were rechecked immediately before the release.
  [Cargo publishing requirements](https://doc.rust-lang.org/cargo/reference/publishing.html#before-your-first-publish)
- [x] Package a README for each crate and record the first release in the
  [changelog](../CHANGELOG.md). Both package READMEs describe the supported
  scope, and the repository documents the experimental adapter boundary and
  contribution guide.
- [x] Review the initial public API and document the [SemVer and MSRV
  policies](release-policy.md). Both crate-level examples passed doctests.
- [x] Document the 0.1 MVP scope and carry broader M8 qualification and the
  M9 large-message replay gap forward to the next roadmap.
- [x] Verified both tarballs and ran the packaged embedded example with Rust
  1.92 on Linux x86_64 CI and local macOS ARM64 from candidate `c839d25`.
  `python3 tools/check_release_packages.py` checks licenses, notices and
  packaged READMEs. Its consumer smoke test resolves both packages from an
  offline local registry. Rerun it after any package changes.
  [Linux package verification](https://github.com/hanar3/aerolith/actions/runs/48790595005/job/150002295956) · [Cargo packaging guidance](https://doc.rust-lang.org/cargo/reference/publishing.html#packaging-a-crate)

### Release order after approval

The codec publication dry run passed on December 11, 2026. crates.io
rejected the first upload because the publishing account needs a verified
email address. The maintainer must verify it in the
[crates.io profile](https://crates.io/settings/profile) before retrying.
The archive upload depends on the codec appearing in the public index.

- [ ] Publish `aerolith-codec` first and confirm Cargo can resolve the intended
  version from the public index.
- [ ] Run the archive publication dry run against crates.io using that codec
  version, then publish `aerolith-archive`. Verify installation and the
  embedded example from a fresh consumer project.
- [ ] Tag the published commit and attach the changelog and compatibility
  notes.
