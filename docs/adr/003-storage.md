# 003 Compatible and recoverable storage

**Status** Accepted

**Problem.** Recorded files must survive compatible restart and exchange with Java even when partial writes and catalog progress disagree. Java maps the catalog, uses positional segment file writes and applies format-specific recovery.

**Decision.** Preserve upstream catalog, mark and segment bytes. Start with safe positional segment I/O and a bounded scratch buffer, one catalog writer, and explicit sync points and recovery. Use narrowly audited mappings where shared-memory interoperability requires them. Evaluate the catalog access strategy against real descriptor volume and mutation order before selecting a mapped implementation.

**Alternatives and cost.** Mapping segment I/O may reduce copy overhead and introduces failure and lifetime risks around truncation, file growth and page faults. A custom journal or storage format brings upgrade and interoperability cost, and would need explicit approval. Positional I/O needs system calls, short-write handling and well-defined serialization of metadata with segment changes.

**M2 implementation.** The Unix storage owner keeps one catalog index of descriptor offsets, uses positioned file I/O, and provides caller-buffered readers for stopped recordings. The catalog reserves the next ID before publishing a length field, so an interrupted write can leave an unused ID without invalidating an older entry. The owner stops accepting writes after a storage I/O failure and recovers unfinished positions on reopen. Rust owners coordinate through a file lock and expose the upstream mark heartbeat to Java. Stable active owners were checked in both directions. Simultaneous mixed-runtime startup remains outside the verified contract.

**Gate.** Two-way Java directory handoffs with checksums, sparse starts, term rollover and catalog growth. Inject crashes and I/O failures at file creation, sync and metadata transitions; verify reported and recovered positions and idempotence. Profile syscall costs, cache state, throughput and tails across all sync levels.
