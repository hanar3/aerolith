# Safety and failure invariants

The production crates forbid unsafe Rust and the first-party unsafe inventory is empty. The standalone native probe reaches unsafe code through its experimental dependency and is outside the production workspace. The experimental M3 adapter introduces no first-party unsafe blocks. Its dependency borrows only a committed fragment or block, with offset and length bounded by the term, while its owner keeps the image and subscription alive and withholds the subscriber position update until the callback succeeds. The patch also fixes the candidate's driver-layout constant. The adapter still inherits upstream mapping, aliasing and atomic code that requires review before production adoption.

M4 adds raw replay through the same experimental dependency with no new unsafe blocks. The exclusive publication owner validates term identity, offset and frame bounds before writing. It copies the frame and replaces publication identity before releasing the first frame length to the driver. Padding publishes its header and advances its logical extent. The core changes its replay position only after a successful offer. Stop and completion release the cursor and publication. The driver integration covers term rotation and fragment visibility. Shared-memory lifetime and aliasing review remains part of production qualification.

M5 bounds control messages and the per-session response and token counts. It binds replay tokens to a recording and authenticated control session and checks expiry before using a different request image. The experimental adapter checks channel size before passing a URI to the candidate's 512-byte driver command buffer. Applications supply authentication and authorization policy through owner-thread callbacks. Choose a policy appropriate to the trust boundary. The default admits peers with access to the configured control channel.

M6 narrows the catalog range before erasing bytes and validates a detached
prefix before making it visible. A crash after the narrower range is written can
leave hidden files or bytes. Repeating truncate at its committed stop or
reissuing whole-recording purge finishes cleanup. Restart refuses to infer data
across a missing visible segment. Offline inspection opens the catalog and mark
read-only and holds a shared Rust lock while checking the Java heartbeat.
Coordinate Java startup externally during inspection and recovery. Filesystem
power-loss behavior remains unqualified.

Writable startup resolves staged links under exclusive ownership. A canonical
path with a different inode fails recovery. Atomic catalog replacement keeps
both migration range edits together and pairs changed descriptors with their
CRC. Explicit repair of an unfinished checksummed recording removes a
checksum-invalid final frame after validating the retained prefix and checking
for a zero suffix. See the [M6 filesystem and handoff limits](compatibility.md#m6-storage-management-verification).

M7 binds a replica to a single source replay session and validates join
position and stream geometry before opening its writer. The destination holds
the recording reservation through cleanup and rejects conflicting history
edits. It never writes a partial frame past a requested stop. Record-position
counters advance after storage accepts the block. Synchronization after a
formerly live replay requires a matching source stop-position response.

M7 uses the same adapter to submit manual destination commands and read image progress. The adapter reads only active local socket counters with a matching subscription status ID and checks the address length against the counter key before borrowing the bytes. Subscriber callbacks borrow within the owning duty cycle, and accepting a complete aligned block is the only path that advances its delivery cursor. The live recording handoff retains one writer and one position counter. M7 adds no first-party unsafe code.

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
