# Release policy

The 0.1 release is an MVP targeting Aeron 1.54.3. Linux x86_64 and macOS
ARM64 are the initial Archive package smoke-test targets. The Archive
service, client and storage modules are Unix-only. The codec crate parses
and encodes bytes without an operating-system-specific runtime. Rust 1.92
is the minimum supported version for both crates.

## Public API

The Archive crate exposes the embedded storage API, caller-driven Archive
client and service, and replaceable transport traits. Embedded event replay
supports single-frame events. The codec crate exposes Archive and mark
message headers, template lookup and checked encode/decode, plus stored
DATA and PAD frame layouts. Template metadata describes the pinned upstream
schema. The generated implementation remains private.

Both crates follow Cargo's pre-1.0 SemVer conventions. Breaking Rust API or
supported-behavior changes require a new minor version. A higher MSRV is a
breaking support change. Document Rust API changes separately from any
change to wire compatibility or on-disk compatibility. See the
[compatibility matrix](compatibility.md) for qualified formats and behavior.

## MVP scope

The repository's native `aeron-rs` adapter is experimental. The packages
ship the Archive APIs and embedded example. Broader multi-host qualification
and large-message replay optimization remain tracked on the
[next roadmap](roadmap.md#next-roadmap). See [benchmarking](benchmarking.md)
for the measured replay gap and test environment.

Use [AGENTS.md](../AGENTS.md) as the contributor's engineering guide. Before
preparing a release, follow the [crates.io checklist](roadmap.md#cratesio-release-checklist).
