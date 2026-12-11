# Changelog

## 0.1.0 release candidate

- Add native Rust Archive recording, replay, replication, and a caller-driven
  Archive control client with a replaceable transport.
- Add embedded event recording and replay without a Media Driver, plus an
  offline archive inspection and recovery tool.
- Add checked SBE codecs for the pinned Aeron 1.54.3 Archive and mark schemas.
- Include the Apache-2.0 license and applicable upstream attribution in both
  Cargo packages.

The standalone native adapter remains experimental and lives in the
repository. The [compatibility matrix](docs/compatibility.md) records verified
behavior, and the [roadmap](docs/roadmap.md#next-roadmap) tracks remaining M8
qualification and M9 performance work.
