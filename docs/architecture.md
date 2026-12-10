# Proposed Rust architecture

The reference is Aeron 1.54.3. See [upstream analysis](upstream-analysis.md) for source paths and [compatibility](compatibility.md) for independently versioned interfaces. The M0 design is approved, with a replaceable transport required from M1.

```mermaid
flowchart LR
  U[Existing Aeron clients] <-->|Archive SBE and Aeron streams| D[Upstream Media Driver]
  D <-->|Mapped commands, counters and logs| T[Native Rust Aeron client]
  T <--> C[Archive conductor]
  T <--> W[Recorder]
  T <--> R[Replayer]
  C --> M[Catalog and mark file]
  C <-->|Bounded commands and completions| W
  C <-->|Bounded commands and completions| R
  W --> F[Recording segments]
  F --> R
```

## Ownership and scheduling

| Owner | State and interface | Upstream model |
| --- | --- | --- |
| Runtime | Validated configuration, worker start/stop, directory lease, idle strategies and join results | `Archive.Context`, `Archive`, `ArchivingMediaDriver` |
| Conductor | Control routing and sessions, authentication and authorization, recording and replay admission, catalog mutations, listing cursors, replication and segment-operation state | `ArchiveConductor`, `ControlSession`, `ReplicationSession`, list and delete sessions |
| Recorder | Per-image sessions, segment writer and checksum scratch, written position and terminal result | `RecordingSession`, `RecordingWriter`, `DedicatedModeArchiveConductor` |
| Replayer | Per-session file reader, position limit, exclusive publication and reusable scratch, retry state | `CreateReplayPublicationSession`, `ReplaySession`, `DedicatedModeArchiveConductor` |
| Transport client | Driver lifecycle, command and response rings, image and publication access, counters, socket work delegated through driver | `ClientConductor`, `Image`, `ExclusivePublication` |

Use a single duty-cycle model for caller-driven, shared-thread, and dedicated conductor/recorder/replayer modes. `Archive.Context` chooses these modes upstream. Execute each step with a configured work allowance, make idle strategy a runtime policy, and pass immutable session snapshots or ownership through bounded queues only in dedicated mode. The caller-driven mode must document that a poll can perform filesystem I/O. An ordinary async executor would still need bounded blocking-I/O ownership and control over scheduling. A thread per session increases scheduler and resource variance. Measure duty-cycle fairness and tail latency before adding specialized synchronization. See [ADR 002](adr/002-duty-cycles.md).

In dedicated mode, avoid assuming client handles are transferable. Construct and use non-`Send` handles on their owner thread, subject to the transport gate. Reserve completion capacity at admission so a worker can always report its terminal result. Apply bounded work per cycle so an active recording or large listing cannot monopolize the conductor. Separate driver command progress from blocking file work when needed. Any extra driver client must justify its counter, subscription, and image ownership semantics. The transport acceptance test must prove this composition against upstream. An invoker can retain one owner for all handles as an initial integration slice.

## Critical paths and failure ordering

**Record.** A request establishes a subscription and subsequent image availability establishes a recording. Validate admission and reserve resources before acknowledging the relevant upstream transition. Borrow a contiguous image block for the duration of the write. Position advances after the complete block and configured sync. Expose the transport-facing recording counter in Aeron's counter system and retain its identity until a replay can observe the final catalog state. Keep the published written position distinct from persistence guarantees at sync level 0. A write or rollover failure must report a terminal outcome with the last supported position. Check how upstream treats errors after bytes were written.

**Replay.** Validate the descriptor, starting frame, channel and limits before opening an exclusive publication. Acknowledge its session ID once the driver registers it, then wait for a subscriber. In M4 each session owns one cached segment file, one MTU-sized scratch buffer and one pending frame. It attempts at most one frame per duty cycle. A retry preserves the frame and position. The requested length may end inside the final frame. The recorded extent and external bounding counter must cover the whole frame. When a counter slot retires or is recycled, retain the final bound observed for the original registration. When recording stops, read the final catalog position. Account for the full logical length of term padding and release resources on cancellation, timeout, disconnect or completion. Batching aligned data frames is a future optimization subject to benchmark and compatibility evidence.

**History edits.** The storage owner serializes edits with reads and appends. Detach updates the catalog start and retains ordinary segment names. Attach checks the complete incoming prefix before publishing a new start. Truncate validates its boundary and commits the smaller stop before clearing bytes. Whole-recording purge commits the upstream deleted state before unlinking. The control owner blocks purge while replay is active, fences detach at the replay cursor, and discards replay state after truncation before polling it again. Synchronous filesystem scans and edits keep the ordering visible in this slice. Measure them and budget the work before admitting destructive operations on a latency-sensitive conductor.

Deleting files first would leave the original catalog pointing at missing data
after an interruption. Publishing the shorter range first can leave residual data
that the reader cannot reach. The pinned Java conductor uses the same logical
ordering for truncate and purge, then hands file deletion to a worker. The Rust
slice completes the I/O on the owner and only then emits DELETE. The handoff
fixtures check byte ranges and the storage tests simulate interruption immediately
after the catalog update. Cross-recording migration stages verified segment hard links before one atomic
catalog replacement updates both ranges. Upstream renames each file and then
updates the ranges separately. The staged links let Aerolith recover either
side of publication without copying payloads. Restart resolves only staged
files with matching inode identity against the committed range or the recording
tombstone. Prefix purge and recording purge use the same link mechanism. A
host interrupted during staging must recover in Rust before handing the
directory to Java.

**Catalog updates and checksums.** Fixed checksum-free position edits keep the
upstream in-place layout. Variable-length channel rewrites and edits coupling a
descriptor to its checksum use a validated replacement file. This costs a
catalog scan and a new index while retaining the old snapshot until the
replacement is published. Segment CRCs cover aligned payload bytes and occupy
the upstream session-ID slot. The replay transport restores publication
identity. Java directory handoffs verify these formats. Measure the copy and
catalog rewrite costs before optimizing.

**Control.** The Archive binds a session to its request image and retains one listing cursor and a bounded response queue per session. Authentication may accept, challenge, or reject. Policy callbacks run on the Archive owner with bounded credential and principal data. Authorize by schema and template before dispatch. The queue retains replies across backpressure and a timeout reclaims stalled sessions. Listings advance one entry per duty cycle and retain their slot until the final response is published. Compare this against the upstream conductor's larger scan batches when measuring listing throughput. The client is also caller-driven with one outstanding command. It exposes descriptors and asynchronous signals as events, scopes replies by session and correlation, and reports a timeout without automatically retrying a mutation.

**Replication.** The destination owner drives one bounded state machine per
session. A source Archive client obtains the descriptor and starts replay.
The destination validates image geometry and join position before extending
its recording. The existing storage writer commits aligned blocks and
updates the type-100 recording counter. A bounded replica checks the stop
against frame boundaries, and a live-follow replica verifies the final
source stop before reporting synchronization. The committed destination stop
can serve as the next request's start. Each replication has a separate source
control session and shares the Archive's recording-writer budget.

Tagged replication uses a manual UDP subscription, where the adapter can
resolve an ephemeral receive port. Response-mode replication registers the
receiver first, obtains a source replay token, and sends the replay command
over an exclusive control publication associated with that receiver. For a
live merge, the destination only removes the replay path at the recorded
tail with two active transports feeding the same image. It transfers the
existing subscription, writer and counter to the normal recording loop before
emitting MERGE and ending replication. The recording can continue without a
new writer, position reset, or counter allocation.

**Replay merge and persistent subscriptions.** The client duty cycle owns the
Archive connection and data subscription. It queries the recording's maximum
position and uses manual UDP destinations to keep replay and live traffic in
one image. As in upstream ReplayMerge it checks the term-based catch-up
window and waits for overlapping transports. The application accepts or
declines complete aligned blocks. Acceptance advances the resume cursor.
Persistent delivery can replace a failed connection and reopen replay from
that cursor, and refreshes a stopped descriptor to discover an extension.
The application owns checkpoint persistence and any fragment assembly.
The adapter extension exposes destination commands, resolved local endpoints
and image progress while driver handles stay behind the transport seam.

**Storage and shutdown.** One writable process owns the directory. Conductor serializes mutations and reserves recording/range use against worker starts. A destructive operation starts only when the relevant upstream state allows it and the affected readers/writers have reached the necessary handoff. Match stop-position persistence, signals and delete scheduling per operation. During shutdown, stop admission, request worker termination, collect terminal progress, release worker resources, persist catalog and close the mark file last. Validate fault outcomes around disk full, file creation/sync, rollover, catalog updates, deletion/rename, and process kill. The persistent format and sync policy follow [ADR 003](adr/003-storage.md).

## M3 recording duty cycle

`RecordingArchive` owns the transport and storage on the caller thread. Each duty cycle services control input, recording images and bounded outbound queues. Transport registration and response offers progress across passes. A start command returns the subscription registration ID when registration succeeds. Each admitted image gets its own descriptor and type-100 counter. The writer advances storage before the transport consumes the block and publishes the recording position. A stop writes the descriptor before retiring the counter and queuing the STOP signal. The IPC control path and local recording transport were exercised with both upstream drivers through the standalone native adapter.

## Replaceable transport

The Archive owns a small transport interface and accepts an adapter at construction. The library and CLI can select the default native adapter, and tests can construct the same Archive core with a deterministic one. A replacement implements the same interface and can be selected for a new Archive instance without modifying control, recording, replay, catalog, or storage code.

Keep backend buffer types, publication and image handles, errors, and shared-memory details inside the adapter. The interface preserves transport semantics the Archive needs, including scoped access to frame blocks, positions and counters, raw frame and padding publication, and distinct backpressure and disconnect outcomes. Organize operations around owner-local handles. Prefer static dispatch on recording and replay paths, and confirm the cost at the transport gate. Grow the interface when a verified Archive behavior needs an operation.

## Module and crate interfaces

| Proposed boundary | Why it earns a boundary | Verification |
| --- | --- | --- |
| Internal workspace codec crate | Server, client, fixtures and inspection need the same versioned schema logic. Keep generated names private to the project and enforce a checked ingress. | Byte vectors from Java and C, deterministic regeneration, old acting-version cases and malformed-input tests |
| Archive library with private storage, runtime, control, and session modules | A single public crate avoids prematurely committing to the catalog or worker internals. It exposes validated configuration, archive lifecycle, structured errors, and an explicitly polled client with an optional blocking convenience surface. | Public API examples, trait assertions for promised Send/Sync, end-to-end upstream client scenarios |
| Archive-owned transport interface with interchangeable adapters | The native client and deterministic adapter serve the same Archive core. A separately maintained native client extension can live in its own crate. | Shared adapter contract tests and the native-client gate in [ADR 001](adr/001-transport.md) |
| CLI binary target in the archive package initially | Shares configuration and disk verification without publishing those internals. Revisit a distinct crate for independently distributed tools. | Process startup/exit, archive inspection and offline mutation gates |

A single crate with private codec modules is viable if code generation has no distinct build cost or consumers. Revisit before stabilization. Keep typed IDs and checked positions internally. Avoid locks across filesystem or transport calls. Document allocations, blocking, timeout, backpressure and Send/Sync per public entry point. Use safe positional I/O and bounded buffers first and profile mapping, cache layout, preallocation, copying and batching with the benchmark gates.
