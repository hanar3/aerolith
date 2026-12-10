# Safety and failure invariants

The production crates forbid unsafe Rust and the first-party unsafe inventory is empty. The standalone native probe reaches unsafe code through its experimental dependency and is outside the production workspace. The experimental M3 adapter introduces no first-party unsafe blocks. Its dependency borrows only a committed fragment or block, with offset and length bounded by the term, while its owner keeps the image and subscription alive and withholds the subscriber position update until the callback succeeds. The patch also fixes the candidate's driver-layout constant. The adapter still inherits upstream mapping, aliasing and atomic code that requires review before production adoption.

## Invariants to establish

| Area | Required invariant | Evidence |
| --- | --- | --- |
| Decoder | Every header, field, variable length and offset is checked before slicing, interpreting or allocating. Validate aligned length and position arithmetic independently of configuration. | Golden bytes, property tests, cargo-fuzz and Miri |
| Driver mappings | Borrow lifetime cannot outlast the owned mapping. Cross-process writer regions are never exposed as ordinary shared immutable references if mutable concurrently. Match field widths, alignment, byte order, volatile/atomic semantics and publication protocol. Keep all backing files live until mapped users quiesce. | Upstream field and ordering audit, subprocess tests with both drivers, Miri for local abstractions |
| Recording | An image block is consumed within its valid lifetime. Only its owner writes a segment. A visible position describes bytes written through the configured step, with durability separately documented. | Forced short writes, ENOSPC, interruption and position assertions |
| Replay | Worker does not read past admitted limits or valid frames. Reused counters cannot be mistaken for the original recording, retries cannot skip data, and destructive operations coordinate with open readers. | Deterministic work schedules, real-driver cancellation, limit and backpressure tests |
| Catalog and directory | One mutator owns descriptor and index updates. Index references must survive buffer or file growth safely. Admission, recovery, versions and mark-file ownership precede operations. | Crash/restart tests, two-way archive opening and competing-process tests |
| Queues and shutdown | State transitions have one owner. Work and notifications have bounded memory with explicit overflow behavior. Terminal outcomes reach the conductor before resources and counters are reused. | Loom for in-process protocols, stress tests with bounded budgets, failure injection |

Enable `#![deny(unsafe_op_in_unsafe_fn)]` when the first Rust crate is added. Each unsafe site needs a nearby safety invariant, necessity and safe abstraction. Review aliasing, lifetime, alignment, OS truncation and concurrency explicitly. Keep dedicated tests. Require an independent review of any unsafe trait implementation and an ownership argument that accounts for platform and cross-process behavior.

The inventory records path and symbol, unsafe operation, invariant and enforcement, rationale for lacking a safe alternative, tests, and reviewer. Miri covers only compatible in-process code. Loom models chosen Rust synchronization. Neither proves a Java/C shared-memory contract. Exercise process and power-loss expectations separately and state the filesystem assumptions behind each claim.
