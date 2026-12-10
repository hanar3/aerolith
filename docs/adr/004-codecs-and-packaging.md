# 004 Codec and crate boundaries

**Status** Accepted

**Problem.** The archive client, server, storage metadata and test tools must share exact SBE layouts without committing downstream users to generated or unchecked internals. Upstream builds codecs from pinned XML and uses explicit acting-version decoding.

**Decision.** Start with an internal codec crate using pinned schema and deterministic generation, consumed by one main archive library. Check bounds before exposing data to runtime modules. Keep the CLI as a binary target at first. Keep transport backend details behind the Archive-owned interface. Extract a backend into a separate package when independent maintenance or reuse justifies it.

**Alternatives and cost.** Handwritten codecs can make narrow validation easy and can drift from XML as templates change. Directly exposing generated types couples downstreams to generator and schema revisions. Keeping all codecs in one crate can simplify packaging. Extracting an internal crate adds version/dependency bookkeeping and improves format-only verification and build separation when multiple targets reuse it.

**M1 implementation.** SBE 1.42.1 generated Rust successfully. Its buffer readers use direct indexing and require an independent checked boundary. The current codec generates a compact layout table from the pinned XML using Python’s standard library. The Rust encoder and decoder use that table with checked lengths and borrowed input. The reference harness tests the choice against Java and C bytes.

**Gate.** Compare Rust bytes and decoding against pinned Java and C vectors, including schema evolution and disk headers. Confirm deterministic generation and a minimal dependency tree and interface. Check package dry-runs, existing clients and scoped benchmarks before stabilizing names or crate boundaries.
