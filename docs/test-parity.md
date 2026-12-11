# Upstream test parity

This inventory is pinned to Aeron 1.54.3. Each named declaration below is **pending** unless a later entry supplies a Rust test and its result. Parameterized declarations count once. Record their parameter sources and invocation cases when porting. Non-test helpers, standalone transport tests and other modules' downstream uses of Archive are outside this inventory. Discover cluster or driver cases separately when a relevant contract is implemented.

## First mapped scenarios

| Original test | Proposed Rust test | Preserve | Status and differences |
| --- | --- | --- | --- |
| `RecordingSessionTest.shouldRecordFragmentsFromImage` | `record_fragments_from_image` | Block consumption, write and recording-position progression | Pending. Drive a deterministic fake image before the live-driver case. |
| `ReplaySessionTest.shouldNotReplayPartialUnalignedDataFromFile` | `replay_rejects_partial_unaligned_frame` | No partial frame reaches the publication | Pending. Preserve exact upstream outcome. |
| `ReplaySessionTest.shouldNotWritePaddingIfOfferBlockFails` | `replay_retries_block_before_advancing_or_appending_padding` | Position and padding ordering under failed offer | Partial. The Rust contract test passes with an injected adapter. Upstream session setup and real publication remain pending. |
| `ReplaySessionTest.shouldDoCrcForEachDataFrame` | `replay_checksums_each_data_frame` | Multi-frame per-frame checksums and output | Pending. Retain fixture coverage and checksum mode. |
| `ArchiveReplayTest.shouldNotExitWhenFollowingAnEmptyLiveRecording` | `ReplayInterop.active` | Empty active recording remains followable | Verified with the unmodified Java client and both pinned drivers. The fixture also checks padding, fragments and final EOS. |
| `ArchiveAuthenticationTest.shouldBeAbleToRecordWithAuthenticateOnChallengeResponse` | `challenge_auth_then_record` | Credentials, session responses and recording outcome | Pending. Use unmodified Java client first. |
| `ManageRecordingHistoryTest.shouldDetachThenAttachWhenStartNotSegmentAligned` | `detach_attach_late_join` | Start position and segment prefix handling | Pending. Compare directory and replay bytes. |
| `ReplicateRecordingTest.shouldReplicateLiveRecordingAndStopAtSpecifiedPosition` | `replicate_live_to_limit` | Exact fence, descriptor and signals for each upstream variant | Pending. Exercise Java→Rust and Rust→Java when both roles exist. |

## M1 binary and contract tests

- `java_reference_covers_both_schemas` and `c_reference_matches_archive_vectors` compare exact encoded bytes and decoded fields against pinned Java and generated C codecs.
- `older_control_response_uses_acting_block_and_schema_null` and `auth_connect_before_client_info_keeps_credentials_and_absent_field` exercise versioned fixed and variable field access. Older peers still need live session tests.
- `variable_length_and_output_capacity_are_checked`, proper-prefix truncations of reference vectors, the segment geometry property loop, and the decoder fuzz target exercise malformed and boundary inputs.
- `invalid_block_and_overflow_do_not_reach_the_adapter` and `replay_accepts_partial_padding_header_at_term_boundary_then_data_in_the_next_term` exercise checked replay handoff.

## M2 storage evidence

| Upstream behavior | Rust or interoperability test | Status |
| --- | --- | --- |
| `CatalogTest` entry framing, index lookup and growth | `catalog_refuses_corruption_and_capacity_without_consuming_an_id`, `preserves_reserved_ids_and_grows_catalog_for_variable_descriptors` | Partial. Growth, limits, malformed lengths and ID reservation pass. Catalog replacement and checksum cases are pending. |
| `RecordingWriterTest` segment creation, sparse join and padding writes | `writes_concurrent_recordings_with_sparse_join_padding_and_rollover` and `failed_segment_rollover_poisons_writer_and_recovery_keeps_written_frame` | Partial. Direct storage tests verify frame bytes and positions with injected file collision. Live image and recorder plumbing are pending. |
| `CatalogTest` recovery and page-straddle validation | `reopening_unfinished_recording_stops_before_a_physically_truncated_frame`, `rejects_a_possibly_torn_final_page_straddling_frame` and the process-kill handoff case | Partial. Exact unfinished stop and refusal of a suspicious tail pass. Offline verification and repair remain pending. |
| `ArchiveMarkFileTest` lifecycle and active-owner rejection | `live_owner_and_invalid_config_are_rejected` and cross-runtime owner cases in `storage_handoff.py` | Partial. Each runtime rejects a stable active owner of the other. Split mark directories and simultaneous mixed-runtime startup remain unqualified. |
| Java service storage and replay formats | `storage_handoff.py` plus `StorageHandoff.java` | Verified for the tested checksum-free IPC fixture. Java and Rust each append to a directory created by the other. Java verifies the Rust payload, position and reserved value. |

The embedded payload adapter follows the frame layout in Aeron
`ExclusivePublication.appendUnfragmentedMessage` and uses the existing
Archive padding and segment writer. The storage tests cover exact payloads
after reopening, term rollover and ID wrap, oversize rejection, and rejection
of fragmented frames without consuming them. A pinned Java Archive also
opened the embedded example directory and replayed all three event payloads
at positions 64, 128 and 192. The driver-free API is a Rust convenience over
the upstream format.

### Archive Explorer smoke verification

On macOS ARM64, the local HTTP explorer listed and previewed a recording
written by `application_integration`. An HTTP submission wrote a new
recording across a term boundary. The smoke check verified the exact stop
position, UTF-8 and hex previews, catalog pagination, persistence on reopen,
and rejection of oversized entries and cross-origin writes. The explorer
uses the existing catalog listing and embedded event APIs. The upstream
`describeRecordingShouldDescribeExistingRecording` and
`describeRecordingsShouldNotShowNonValidRecordings` cases cover the related
catalog behavior. Separate HTTP smoke runs listed, previewed, and wrote
recordings with CRC-32 and CRC-32C, and checked the missing-checksum diagnostic.

## M3 recording evidence

- `RecordingInterop.java` runs the unmodified Java Archive client against the Rust service with each pinned driver. It checks the IPC control handshake, duplicate start and unknown recording errors, type-100 counter discovery, position queries, START/STOP signals, multiple images, IPC/UDP/spy capture, live rollover and auto-stop. The harness verifies the resulting segment bytes. This covers parts of `BasicArchiveTest`, `ArchiveSystemTest` and `RecordingSessionTest.shouldRecordFragmentsFromImage`.
- `recording_signals_and_progress_follow_storage_through_backpressure_and_auto_stop` exercises the same service with a deterministic adapter and checks response ordering and completion.
- `invalid_registration_gets_correlated_error_and_rejected_block_does_not_advance` injects an asynchronous registration failure and malformed frame. The control error retains the request correlation and the invalid frame advances neither subscriber nor recording position.
- Full upstream test ports, reference C client sessions, Linux execution and production adapter fault testing remain pending.

## M4 replay evidence

| Upstream behavior | Rust or interoperability test | Status and differences |
| --- | --- | --- |
| `ArchiveReplayTest.shouldNotErrorOnReplayThatHasAlreadyStopped` and `AeronCArchiveTest.shouldRecordAndCancelReplayEarly` | `ReplayInterop.active`, `finite_length_rounds_to_a_frame_and_cancellation_is_idempotent` | Partial scenario mapping. Repeated stop succeeds and a cancelled image closes while a second live replay continues. This fixture uses the Java client with both drivers. |
| `ReplaySessionTest.shouldNotWritePaddingIfOfferBlockFails` | `replay_retries_the_same_frame_and_never_reads_a_reused_counter_as_a_limit`, `ReplayInterop.active`, and `ReplayInterop.slowConsumer` | Partial. Rust forces a failed data offer and observes a byte-identical retry. The real fixtures cover term padding, position and fragment flags, and pause and resume under IPC flow control with exact sequence and positions. |
| `AeronCArchiveTest.shouldRecordThenBoundedReplay` | `ReplayInterop.stopped` and the deterministic counter test above | Partial. The Java fixture raises a real replay counter between frames. Rust injects a partial frame bound and counter reuse. The reference C Archive client scenario remains pending. |

## M5 control evidence

| Upstream behavior | Rust or interoperability test | Status and differences |
| --- | --- | --- |
| `ArchiveAuthenticationTest.shouldBeAbleToRecordWithAuthenticateOnChallengeResponse` and challenge rejection scenarios | `ControlSecurityInterop`, `challenge_gates_commands_and_denial_preserves_correlation`, `rejected_challenge_retries_the_reply_before_closing` | Partial. An unmodified Java client completes a challenge on both drivers. Tests verify rejection and deny the recording mutation while allowing Archive ID lookup. The Rust client also completes a challenge against the Java service. |
| `ArchiveListRecordingsTest` and subscription listing tests | `ControlInterop`, `control_client.c`, `listing_holds_its_slot_during_response_backpressure` | Ranges, exact-ID and URI filters, terminal codes and subscription counts pass. C verifies a single descriptor and exact stop position. |
| `ArchiveResponseClientTest.shouldReplayUsingIpcReplayChannel` | `ControlInterop` | Partial parameter coverage. Java opens IPC response-mode control and obtains a token for IPC response-mode replay, preserving position and payload. |
| `ControlSessionTest` response deadline and slot cleanup | `stalled_response_expires_and_releases_the_only_control_slot` | Deterministic transport forces response backpressure and verifies that a subsequent connection acquires the sole slot. |
| `AsyncAeronArchiveTest` connect and command flow | `client_check.rs` | Partial. The Rust client uses polling with both services and verifies correlation, busy handling, descriptor and subscription listings, close, and finite replay. |

## M6 storage management evidence

| Upstream behavior | Rust or interoperability test | Status and differences |
| --- | --- | --- |
| `ArchiveTruncateRecordingTest` truncation range and header boundaries | `HistoryInterop`, `history_edits_preserve_sparse_start_and_clear_the_truncated_tail` | Partial scenario mapping. Range and interior errors have their respective codes. Rust validates before committing the stop. Exact data replay and correlated DELETE pass. |
| `ManageRecordingHistoryTest.shouldDetachThenAttachWhenStartNotSegmentAligned` | `history_interop.py` and `a_bad_detached_file_does_not_publish_a_new_start` | Java and Rust mutually attach a sparse detached prefix. A corrupt prefix leaves the visible start unchanged. Gap and active-replay cases are covered in Rust and Java fixtures. |
| `DeleteSegmentsSessionTest` physical removal and catalog state | `history_interop.py`, `retry_finishes_tail_cleanup_after_the_smaller_stop_was_committed`, and `purge_retries_unlinked_files_after_the_tombstone_was_committed` | Partial. Cleanup is synchronous and emits DELETE after I/O. Direct Rust retries at the persisted stop and deleted state pass after simulated interruptions. |
| `CatalogTest` restart and `ArchiveToolTests` inspection | `recovery_refuses_to_publish_a_stop_across_a_missing_segment`, `read_only_inspection_holds_a_shared_mark_and_detects_corruption` | Structural frame and geometry checks pass. Checksum and repair coverage remains open. |
| `ExtendRecordingTest`, `UpdateChannelSession` | `M6CompletionInterop`, `a_growing_channel_rewrite_preserves_neighboring_descriptors_and_reserved_ids` | Rust extends and updates a Java recording. Java replays the result and extends a Rust-migrated recording in the reverse direction. |
| `MigrateSegmentsTest` | `M6CompletionInterop`, `migration_appends_at_a_segment_boundary_and_refuses_a_conflicting_path`, `restart_resolves_migration_links_on_either_side_of_publication` | Java IPC migration passes against Rust. Injected on-disk states cover both sides of catalog publication. |
| `ChecksumsTest`, `ReplaySessionTest.shouldDoCrcForEachDataFrame`, `ArchiveToolTests` | `storage_completion.py`, Rust checksum and repair tests | CRC-32 and CRC-32C directory handoffs pass. Offline verification detects injected payload damage and explicit repair removes the suffix. |
| `ArchiveMigration_2_3Test` | `storage_completion.py` | Reframes a Java recording as a 2.1 fixed-slot fixture. Rust converts to a new directory and Java replays. |

## M7 replication and subscription evidence

| Upstream behavior | Rust or interoperability test | Status and differences |
| --- | --- | --- |
| `ReplicateRecordingTest` stopped, bounded and resumed scenarios | `ReplicationInterop`, `replication_interop.py` | Stopped Java-to-Rust and Rust-to-Java pass. Rust destination stops at the bound and resumes the same ID. An interior frame bound returns a correlated error and retains only the complete prefix. |
| `ReplicateRecordingTest` follow, cancellation and replication signals | `ReplicationInterop.live` | Three concurrent replicas of an initially empty Java recording extend, cancel or complete at independently checked positions. The fixture checks a destination recording counter and same-source isolation. |
| Unknown source | `ReplicationInterop` missing-recording case | Unknown-source error and terminal signal correlate to the replication ID. |
| `ReplicateRecordingTest.shouldReplicateLiveRecordingAndMerge` | `ReplicationInterop.merge` | Adapted to fixed loopback and a dynamic MDC publisher. Checks EXTEND, MERGE, REPLICATE_END, continued recording, exact replay positions and payloads after the handoff. |
| `ReplicateRecordingTest.shouldReplicateStoppedRecordingWithResponseChannel` and tagged scenarios | `ReplicationInterop` | Stopped replication uses a UDP response channel and explicit source control response channel. Tagged subscription resolves an ephemeral port. Both replay the full result including term rollover and reserved values. Shared tagged follower coverage remains open. |
| `ReplayMergeTest.shouldMergeFromReplayToLive` | `ReplicationInterop.merge` and `subscription_check` | Native client joins pinned Java replay at a mid-recording position using a wildcard replay destination. It checks the merge position and continues receiving live frames to the agreed position. |
| `PersistentSubscriptionTest.shouldReplayFromSpecificMidRecordingPosition` | `subscription_check` | A declined aligned block is redelivered at the same position. The factory retries an initial disconnected result and the client consumes the stopped Java recording to the confirmed tail. |
| `PersistentSubscriptionTest.shouldRecoverWhenThePersistentPublicationIsRestartedWhileOnLive` | `ReplicationInterop.merge`, native `persistent-live` probe | Closes a real live publication, waits for recovery, extends the source with a new session, and asserts a second merge and gap-free delivery. The fixture uses dynamic receive ports. |

## M8 verification

| Check | Evidence against Rust | Scope |
| --- | --- | --- |
| Recording, control and replay | `recording_interop.py --replay --control --c-client /path/to/control_client` | macOS ARM64, both pinned drivers. Java drives recording, replay, listing and response-mode replay. The C client verifies descriptor and position. The Rust client also connects to the Java Archive and replays its recording. |
| Storage and recovery | `storage_completion.py` | macOS ARM64. Java replays the results of Rust migration, CRC-32 and CRC-32C repairs and legacy major-2 conversion. |
| Replication and subscription | `replication_interop.py` | Runs the M7 scenarios above. See the platform and driver matrix for successful combinations. |
| `ReplicateRecordingTest` stopped, bounded and resumed remote scenarios | `replication_network.py` | Linux x86_64. The Java source and Rust destination use independent driver, storage and network namespaces. The destination uses the original Java client to verify signals, positions and replayed frames. |

Run the original Java reference suites from the pinned Aeron checkout.

```sh
./gradlew :aeron-system-tests:test --no-daemon \
  --tests '*ReplayMergeTest' --tests '*ReplicateRecordingTest' \
  --tests '*PollingPersistentSubscriptionTest'
```

The Linux ARM64 Java baseline passed all 202 cases with 1 GiB of container
shared memory. The total includes 39 replication cases, three replay-merge
cases, and 160 persistent-subscription cases. The ARM64 macOS Java baseline
passed 192 of 202 cases. Ten uncontrolled
persistent-subscription cases could not bind the fixed UDP port 2000.
An isolated rerun on macOS also encountered port contention. All three original C suites passed on isolated Linux ARM64 with 1 GiB of
shared memory. The C `aeron_archive_test` executable also passed on macOS. On macOS the C persistent-subscription
executable stopped during Archive startup after a bind failure on UDP
port 8010. The C resilience executable passed 46 of 50 cases, with failures in
restart, Archive unavailable while live, and two dropped-response timeout
scenarios.

The C baseline selects these original targets with `ctest --output-on-failure`
after configuring the pinned checkout with `AERON_TESTS=ON`,
`AERON_SYSTEM_TESTS=ON`, `BUILD_AERON_ARCHIVE_API=ON`, and
`BUILD_AERON_DRIVER=ON`.

The original suites construct Java Archive and, for subscriber scenarios, the
Java client implementations. They are a reference baseline. The Aerolith
fixtures drive the Rust roles at the protocol boundary and map their
assertions to the cases above. The inventory still lists upstream scenarios
that have no Rust equivalent, including Java-specific listener and counter
tests, tests using internal Java session mocks, and persistent-subscription
modes outside the supported Rust API.

## Verification approach

Run applicable upstream system scenarios through the same Java or C client connected to the Rust server via a harness that swaps endpoints. Server-internal Java tests still require faithful ports. Keep assertions, parameter variants, initial files, timeouts and ordering. Normalize only declared nondeterminism such as absolute timestamps or incidental ID allocation. Compare emitted correlation and ID relationships, ordered signals, payload bytes, reserved values, positions and terminal state. Compare Java service baselines with Java and C clients independently. Run Rust client against Java service; add Rust→Rust as a separate case.

Add deterministic process-kill and I/O fault cases around catalog metadata, segment write, force and rollover, deletion and migration. Include disk full, short writes, corrupt/truncated metadata, malformed SBE, checked arithmetic, capacity limits, slow consumers, backpressure, reconnect, concurrent record/replay and repeat shutdown. Use barriers, explicit state probes, injectable clocks and subprocess handshakes. Use property tests for format/position invariants, cargo-fuzz for parsers, Loom for in-process handoff protocols, Miri for applicable unsafe abstractions, supported sanitizers for native or shared-memory integration, and long-running Linux/macOS/ARM64 jobs as supported.

## Source inventory

For each entry, update the Rust test name, status, compatibility result and justified differences as the scenario is implemented. A suite link points to its source file at the pinned revision.

### Java Archive unit and client tests

444 declarations across 35 files.

#### ArchiveConductorTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java)

- [`startRecordingShouldSendErrorOnMaxConcurrentRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L90)
- [`startReplayShouldSendErrorOnMaxConcurrentReplays`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L105)
- [`startRecordingShouldSendErrorOnLowStorageSpace`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L120)
- [`startReplayShouldSendErrorForBoundedReplayIntoOutstandingDeleteRegion`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L134)
- [`startReplayShouldSendErrorAndNotStartReplayOfEmptyRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L178)
- [`startReplayOfEmptyRecordingShouldNotTakeReplaySlot`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L206)
- [`strippedChannelBuilderShouldCopyKeyParameters`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveConductorTest.java#L239)

#### ArchiveContextTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java)

- [`defaultAuthorisationServiceSupplierReturnsAnAllowAllAuthorisationService`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L162)
- [`shouldUseDefaultAuthorisationServiceSupplierIfTheSystemPropertyIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L168)
- [`shouldUseDefaultAuthorisationServiceSupplierIfTheSystemPropertyIsSetToEmptyValue`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L179)
- [`shouldInstantiateAuthorisationServiceSupplierBasedOnTheSystemProperty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L197)
- [`shouldUseProvidedAuthorisationServiceSupplierInstance`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L214)
- [`shouldThrowIfReplicationChannelIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L233)
- [`shouldDeriveArchiveClientContextResponseChannelFromArchiveControlChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L240)
- [`shouldThrowConfigurationExceptionIfUnableToDeriveArchiveClientContextResponseChannelDueToEndpointFormat`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L248)
- [`shouldThrowConfigurationExceptionIfUnableToDeriveArchiveClientContextResponseChannelDueToEndpointNull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L255)
- [`shouldThrowIllegalStateExceptionIfThereIsAnActiveMarkFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L262)
- [`shouldValidateThatSessionCounterIsOfTheCorrectType`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L279)
- [`markFileDirShouldReturnExplicitlySetDirectory`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L288)
- [`configurationMarkFileDirReturnsNullIfPropertyNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L300)
- [`configurationMarkFileDirReturnsValueSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L307)
- [`concludeShouldCreateMarkFileDirSetViaSystemProperty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L322)
- [`concludeShouldCreateMarkFileDirSetDirectly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L345)
- [`concludeCreatesTotalWriteBytesCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L359)
- [`concludeValidatesTotalWriteBytesCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L378)
- [`concludeCreatesTotalWriteTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L388)
- [`concludeValidatesTotalWriteTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L408)
- [`concludeCreatesMaxWriteTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L418)
- [`concludeValidatesMaxWriteTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L437)
- [`concludeCreatesTotalReadBytesCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L447)
- [`concludeValidatesTotalReadBytesCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L466)
- [`concludeCreatesTotalReadTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L476)
- [`concludeValidatesTotalReadTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L495)
- [`concludeCreatesMaxReadTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L505)
- [`concludeValidatesMaxReadTimeCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L519)
- [`archiveIdIsNullValueByDefault`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L529)
- [`archiveIdReturnsAssignedValue`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L535)
- [`concludeUsesSystemPropertyToAssignArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L546)
- [`concludeUsesAeronClientIdIfSystemPropertyIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L563)
- [`concludeUsesAeronClientIdIfSystemPropertyIsEmpty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L574)
- [`concludeUsesAeronClientIdIfSystemPropertyIsSetToNullValue`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L596)
- [`shouldPrintArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L618)
- [`shouldValidateControlMtuLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L628)
- [`shouldValidateControlTermBufferLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L639)
- [`shouldValidateErrorBufferLengthSetExplicitly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L650)
- [`shouldValidateErrorBufferLengthSetViaSystemProperty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L661)
- [`controlChannelEnabledReturnsTrueWhenPropertyIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L680)
- [`controlChannelEnabledReturnsTrueWhenPropertyIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L687)
- [`controlChannelMustBeSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L702)
- [`controlChannelMustBeUdpChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L711)
- [`controlChannelMustHaveValidEndpointSpecifiedIfControlResponseChannelOfTheReplicationClientIsNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L722)
- [`whenControlChannelIsDisabledTheControlResponseChannelOnTheReplicationClientMustBeSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L734)
- [`controlChannelCanBeDisabled`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L750)
- [`closeOrderWhenArchiveOwnsAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L768)
- [`closeOrderWhenAeronClientIsNotOwned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L813)
- [`shouldNotCreateLinkToTheDefaultMarkFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L949)
- [`shouldCreateALinkToTheArchiveMarkFileInAnotherDirectory`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L969)
- [`shouldCreateALinkToTheArchiveMarkFileWhichIsExplicitlyAssigned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L990)
- [`shouldVerifyConductorInvokeModeOnAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1015)
- [`shouldUseExplicitlyAssignedClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1027)
- [`shouldInitializeAeronDirectoryFromTheClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1039)
- [`shouldInitializeArchiveDirectoryNameFromArchiveDir`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1052)
- [`shouldExposeThreadingModeInfoViaDutyCycleTrackers`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1063)
- [`shouldNotSetClientNameOnAnExplicitlyAssignedAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1113)
- [`shouldRequireInvokerModeIfMediaDriverInvokerIsSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveContextTest.java#L1125)

#### ArchiveCountersTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java)

- [`allocateCounterUsingAeronClientIdAsArchiveIdentifier`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L40)
- [`allocateErrorCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L65)
- [`findReturnsNullValueIfCounterNotFound`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L96)
- [`findReturnsFirstMatchingCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L110)
- [`lengthOfArchiveIdLabelCountsNumberOfAsciiDigitsRequiredToEncodeArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L140)
- [`appendArchiveIdLabel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveCountersTest.java#L151)

#### ArchiveLoggingAgentTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveLoggingAgentTest.java)

- [`logAll`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveLoggingAgentTest.java#L82)

#### ArchiveMarkFileTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java)

- [`shouldUseMarkFileDirectory`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L79)
- [`shouldCreateLinkFileToMarkFileDirAndRemoveLinkFileIfArchiveDirMatchesMarkFileDir`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L103)
- [`anErrorOnStartupShouldNotLeaveAnUninitialisedMarkFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L138)
- [`shouldCallForceIfMarkFileIsNotClosed`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L195)
- [`shouldNotCallForceIfMarkFileIsClosed`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L215)
- [`shouldBeAbleToReadOldMarkFileV0`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L234)
- [`shouldBeAbleToReadOldMarkFileV1`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L301)
- [`shouldUnmapMarkFileBufferUponClose`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L374)
- [`activityTimestamp`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L406)
- [`archiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L430)
- [`signalReady`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L453)
- [`shouldAlignMarkFileLengthToFilePageSizeFromAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L476)
- [`shouldAlignMarkFileLengthTo4KIfAeronClientReturnsZero`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L510)
- [`shouldAlignMarkFileLengthToFilePageSizeFromMediaDriver`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L545)
- [`shouldResetActivityTimestampIfMarkFileCreationFailsPartway`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMarkFileTest.java#L574)

#### ArchiveMigration_2_3Test.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMigration_2_3Test.java)

- [`minimumVersion`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMigration_2_3Test.java#L74)
- [`shouldThrowExceptionIfMigrationTimestampFileAlreadyExists`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMigration_2_3Test.java#L80)
- [`migrateEmptyCatalogFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMigration_2_3Test.java#L98)
- [`migrateRemovesGapsBetweenRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveMigration_2_3Test.java#L123)

#### ArchiveTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java)

- [`shouldGenerateRecordingName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L156)
- [`shouldCalculateCorrectSegmentFilePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L168)
- [`shouldAllowMultipleConnectionsInParallel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L209)
- [`shouldRecoverRecordingWithNonZeroStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L259)
- [`shouldListRegisteredRecordingSubscriptions`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L333)
- [`shouldErrorOnLowSpace`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L403)
- [`shouldErrorWhenUnauthorised`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L445)
- [`shouldResolveArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L483)
- [`dataBufferIsAllocatedOnDemand`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L527)
- [`dataBufferReturnsValueAssigned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L539)
- [`replayBufferIsAllocatedOnDemandIfThreadingModeIsDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L549)
- [`replayBufferReturnsValueAssignedIfThreadingModeIsDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L562)
- [`replayBufferReturnsDataBufferIfThreadingModeIsNotDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L572)
- [`recordChecksumBufferReturnsNullIfRecordChecksumIsNull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L583)
- [`recordChecksumBufferIsAllocatedOnDemandIfThreadingModeIsDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L590)
- [`recordChecksumBufferReturnsValueAssignedIfThreadingModeIsDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L604)
- [`recordChecksumBufferReturnsDataBufferIfThreadingModeIsNotDEDICATED`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L615)
- [`shouldResolveControlResponseEndpointAddress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L629)
- [`shouldRunWithControlChannelDisabled`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L671)
- [`shouldTerminateWithActiveRecordingWhenArchiveClientTimesOut`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L724)
- [`shouldReplayPaddingGreaterThanMaxMessageLengthDueToFragmentationNearEndOfTerm`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L755)
- [`shouldRejectArchiveCreationIfAnotherArchiveWithTheSameArchiveIdIsAlreadyRunning`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L858)
- [`shouldAssignClientName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L889)
- [`shouldTimeoutInactiveArchiveClients`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L946)
- [`archiveMarkFileShouldContainArchiveIdSetOnContextConclude`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1047)
- [`closedArchiveClientShouldBeInStateClosed`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1072)
- [`closedArchiveClientShouldBeInStateClosedCustomAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1098)
- [`shouldCreateControlSessionCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1129)
- [`shouldCreateControlSessionCounterIpcConnection`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1182)
- [`shouldConnectUsingInvokersWithAsyncConnect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1245)
- [`shouldEnforceMaxRecordingLimitForStartRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1290)
- [`shouldEnforceMaxRecordingLimitForExtendRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1365)
- [`shouldAllowNewRecordingsWhenPreviousTerminate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1474)
- [`shouldReleaseRecordingSlotWhenRecordingIsStoppedBeforeAnyImage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1523)
- [`newRecordingViaImageShouldBeCheckedAgainstTheMaxConcurrentRecordingLimits`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveTest.java#L1551)

#### ArchiveToolCliTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolCliTest.java)

- [`describeRecordingShouldDescribeExistingRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolCliTest.java#L78)
- [`describeRecordingShouldThrowExceptionOnUnknownRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolCliTest.java#L91)
- [`describeRecordingsShouldNotShowNonValidRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolCliTest.java#L99)
- [`describeAllRecordingsShouldShowAllRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolCliTest.java#L119)

#### ArchiveToolSeparateMarkFileTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolSeparateMarkFileTest.java)

- [`shouldDescribe`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolSeparateMarkFileTest.java#L38)
- [`shouldDescribeRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolSeparateMarkFileTest.java#L58)
- [`shouldSetCapacity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolSeparateMarkFileTest.java#L78)

#### ArchiveToolTests.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java)

- [`verifyRecordingShouldMarkRecordingAsInvalidIfStartPositionIsNegative`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L501)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfStartPositionIsNotFrameAligned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L514)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfStopPositionIsBeforeStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L527)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfStopPositionIsNotFrameAligned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L540)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfStartPositionIsOutOfRangeForTheMaxSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L553)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfStopPositionIsOutOfRangeForTheMaxSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L566)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileNameContainsNoPositionInformation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L579)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileNameContainsNonIntegerPositionInformation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L592)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileNameContainsNegativePositionInformation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L605)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfCannotReadFromSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L618)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfCannotReadFrameFromSegmentFileAtGivenOffset`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L631)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileContainsAFrameWithWrongTermId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L644)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileContainsAFrameWithWrongTermOffset`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L657)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileContainsAFrameWithWrongStreamId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L670)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfSegmentFileContainsIncompleteFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L683)
- [`verifyRecordingValidRecordingShouldComputeStopPositionFromZeroStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L696)
- [`verifyRecordingValidRecordingShouldUseStartPositionIfNoSegmentFilesExist`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L708)
- [`verifyRecordingValidRecordingShouldUseStartPositionWhenNoDataInTheMaxSegmentFileAtAGivenOffset`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L720)
- [`verifyRecordingValidRecordingShouldComputeStopPositionWhenStartingAtALaterSegment`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L733)
- [`verifyRecordingValidRecordingShouldNotUpdateStopPositionIfAlreadyCorrect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L746)
- [`verifyRecordingValidRecordingValidateAllSegmentFiles`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L759)
- [`verifyRecordingInvalidRecordingValidateAllSegmentFiles`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L772)
- [`verifyRecordingValidRecordingTruncateSegmentFileOnPageStraddleValidChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L785)
- [`verifyRecordingValidRecordingTruncateSegmentFileOnPageStraddleNonZeroBytesInEveryPageAfterTheStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L797)
- [`verifyRecordingValidRecordingTruncateSegmentFileOnPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L809)
- [`verifyRecordingValidRecordingDoNotTruncateSegmentFileOnPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L821)
- [`verifyRecordingValidRecordingPerformCRC`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L833)
- [`verifyRecordingShouldMarkRecordingAsInvalidIfCatalogChecksumIsWrong`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L854)
- [`verifyRecordingInvalidRecordingPerformCRC`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L867)
- [`verifyRecordingShouldSkipRecordingIfStateIsDeletedOrUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L880)
- [`verifyRecordingShouldThrowExceptionIfRecordingIsUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L901)
- [`verifyNoOptionsDoNotTruncateOnPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L910)
- [`verifyAllOptionsTruncateOnPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L970)
- [`verifyAllShouldSkipDeletedRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1038)
- [`verifyChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1112)
- [`checksumRecordingLastSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1155)
- [`checksumRecordingAllSegmentFiles`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1177)
- [`checksumLastSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1191)
- [`checksumAllSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1215)
- [`verifyWithChecksumFlagThrowsIllegalArgumentExceptionIfClassNameNotSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1239)
- [`checksumThrowsIllegalArgumentExceptionIfClassNameNotSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1246)
- [`verifyWithoutChecksumClassNameShouldNotVerifyChecksums`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1253)
- [`verifyShouldNotMarkRecordingAsValidIfNoSegmentFilesAreAttached`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1264)
- [`verifyRecordingWithoutChecksumClassNameShouldNotVerifyChecksums`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1287)
- [`verifyThrowsIllegalArgumentExceptionIfApplyChecksumIsSetWithoutChecksumClassName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1299)
- [`verifyRecordingThrowsIllegalArgumentExceptionIfApplyChecksumIsSetWithoutChecksumClassName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1305)
- [`compactDeletesRecordingsInStateInvalidAndDeletedAndDeletesTheCorrespondingSegmentFiles`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1312)
- [`capacityReturnsCurrentCapacityInBytesOfTheCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1355)
- [`capacityIncreasesCapacityOfTheCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1367)
- [`deleteOrphanedSegmentsDeletesSegmentFilesForAllRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1379)
- [`deleteOrphanedSegmentsDeletesSegmentFilesOfTargetRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1421)
- [`deleteOrphanedSegmentsOfAnUnknownRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1463)
- [`markInvalidInvalidatesAnExistingRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1472)
- [`markInvalidThrowsExceptionIfRecordingIsUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1489)
- [`markInvalidThrowsExceptionIfRecordingIsNotValid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1498)
- [`markValidValidatesAnExistingRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1514)
- [`markValidThrowsExceptionIfRecordingIsUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1531)
- [`markValidThrowsExceptionIfRecordingIsNotValid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1540)
- [`dumpShouldPrintDescriptorButSkipDataOfRecordingWhichIsNotValid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ArchiveToolTests.java#L1556)

#### CatalogIndexTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java)

- [`defaultIndexCapacityIsTenEntries`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L33)
- [`sizeReturnsZeroForAnEmptyIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L41)
- [`addThrowsIllegalArgumentExceptionIfRecordingIdIsNegative`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L47)
- [`addThrowsIllegalArgumentExceptionIfRecordingOffsetIsNegative`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L53)
- [`addOneRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L59)
- [`addAppendsToTheEndOfTheIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L74)
- [`addAppendsThrowsIllegalArgumentExceptionIfNewRecordingIdIsLessThanOrEqualToTheExistingRecordingId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L94)
- [`addExpandsIndexWhenFull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L107)
- [`getThrowsIllegalArgumentExceptionIfRecordingIdIsNegative`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L127)
- [`getReturnsNullValueOnAnEmptyIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L133)
- [`getReturnsNullValueIfRecordingIdIsNotFoundSingleEntry`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L140)
- [`getReturnsNullValueIfRecordingIdIsNotFoundMultipleEntries`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L149)
- [`getReturnsOffsetAssociatedWithRecordingId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L161)
- [`getSingleElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L175)
- [`getFirstElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L184)
- [`getLastElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L194)
- [`getLastElementWhenIndexIsFull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L204)
- [`removeThrowsIllegalArgumentExceptionIfNegativeRecordingIdIsProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L223)
- [`removeReturnsNullValueWhenIndexIsEmpty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L229)
- [`removeReturnsNullValueWhenNonExistingRecordingIdIsProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L235)
- [`removeTheOnlyEntryFromTheIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L246)
- [`removeFirstElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L259)
- [`removeLastElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L274)
- [`removeMiddleElement`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L289)
- [`removeLastElementFromTheFullIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogIndexTest.java#L306)

#### CatalogTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java)

- [`shouldCloseAndRemainReadableWhenTheClosingThreadIsInterrupted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L115)
- [`shouldCloseAfterAnInterruptClosedTheChannelDuringAnEarlierWrite`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L139)
- [`shouldUse1KBAlignmentWhenReadingFromOldCatalogFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L165)
- [`shouldComputeNextRecordingIdIfValueInHeaderIsZero`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L180)
- [`shouldThrowArchiveExceptionIfNextRecordingIdIsSmallerThanTheActualLastRecordInTheCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L191)
- [`shouldThrowArchiveExceptionIfNextRecordingIdIsInvalidWriteableCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L204)
- [`shouldNotThrowArchiveExceptionWhenNextRecordingIdIsInvalidIfCatalogIsReadOnly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L217)
- [`shouldReadNextRecordingIdFromCatalogHeader`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L229)
- [`shouldThrowIllegalArgumentExceptionIfCatalogCapacityIsLessThanMinimalCapacity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L241)
- [`shouldReloadExistingIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L253)
- [`shouldAppendToExistingIndex`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L311)
- [`shouldAllowMultipleInstancesForSameStream`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L373)
- [`shouldIncreaseCapacity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L384)
- [`shouldNotDecreaseCapacity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L395)
- [`shouldFixTimestampForEmptyRecordingAfterFailure`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L405)
- [`shouldFixTimestampAndPositionAfterFailureSamePage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L431)
- [`shouldThrowExceptionAfterFailureOnPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L482)
- [`shouldUseChecksumToVerifyLastFragmentAfterPageStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L513)
- [`shouldVerifyLastFragmentWhenZeroLengthFrameIsReadIntoNextBuffer`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L549)
- [`shouldNotComputeChecksumWhenFragmentExceedsRecoveryBuffer`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L587)
- [`shouldDetectTornLastFragmentWhenRecoveryReadStartsInsideAPage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L622)
- [`shouldRecoverRecordingWithNoFrameAfterPageAlignedStart`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L654)
- [`shouldDetectTornLastFragmentWhenRecordingStartsInsideAPage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L673)
- [`shouldFixTimestampAndPositionAfterFailureFullSegment`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L753)
- [`shouldNotGrowCatalogWhenReachingFullIfRecordingsFit`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L797)
- [`shouldGrowCatalogWhenMaxCapacityReached`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L830)
- [`growCatalogThrowsArchiveExceptionIfCatalogIsFull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L862)
- [`growCatalogThrowsArchiveExceptionIfRecordingIsTooBig`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L873)
- [`growCatalogShouldNotExceedMaxCatalogCapacity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L887)
- [`shouldNotThrowWhenOldRecordingLogsAreDeleted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L898)
- [`shouldContainChannelFragment`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L914)
- [`detectPageBoundaryStraddle`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L958)
- [`findLastReturnsNullRecordingIdIfMinRecordingIdIsOutOfRange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L965)
- [`findLastReturnsLastFoundRecordingMatchingGivenCriteria`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L975)
- [`findLastReturnsNullRecordingIdIfRecordingIsInTheInvalidState`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1037)
- [`changeStateIsANoOpIfUnknownRecordingStateIdIsSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1048)
- [`changeStateOfTheIndexFirstEntry`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1058)
- [`changeStateOfTheIndexMiddleEntry`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1064)
- [`changeStateOfTheIndexLastEntry`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1070)
- [`shouldComputeChecksumOfTheRecordingDescriptorUponAddingToTheCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1076)
- [`recordingStoppedShouldUpdateChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1118)
- [`stopPositionShouldUpdateChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1132)
- [`startPositionShouldUpdateChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1146)
- [`extendRecordingShouldUpdateChecksum`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1160)
- [`replaceThrowsArchiveExceptionIfRecordingIdIsUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1176)
- [`replaceRecordingUpdateCatalogFileWhenNewMetadataDoesNotFit`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1220)
- [`replaceRecordingUpdateCatalogFileWhenNewMetadataDoesNotFitAndDifferenceInSizeIsSmall`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1316)
- [`replaceRecordingShouldUpdateMetadataInPlaceWhenShorterThanTheOldOne`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogTest.java#L1405)

#### CatalogViewTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogViewTest.java)

- [`shouldListAllRecordingsInCatalog`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogViewTest.java#L69)
- [`shouldListRecordingByRecordingId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CatalogViewTest.java#L93)

#### ControlSessionAdapterTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java)

- [`shouldHandleReplicationRequest2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L70)
- [`shouldHandleReplayRequest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L134)
- [`shouldHandleBoundedReplayRequest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L177)
- [`shouldHandleReplayTokenRequest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L222)
- [`shouldOpenAndCloseSession`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L251)
- [`shouldNotCloseSessionIfRequestCameFromDifferentImage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterTest.java#L274)

#### ControlSessionAdapterV6Test.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterV6Test.java)

- [`shouldHandleVersion6ReplicationRequest2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterV6Test.java#L53)
- [`shouldHandleVersion6ReplayRequest2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterV6Test.java#L109)
- [`shouldHandleVersion6BoundedReplayRequest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionAdapterV6Test.java#L153)

#### ControlSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java)

- [`shouldTimeoutIfConnectSentButPublicationNotConnected`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L114)
- [`shouldTimeoutIfConnectSentButPublicationFailsToSend`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L128)
- [`shouldRetryAddingControlPublicationWhenResourceTemporarilyUnavailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L144)
- [`shouldChangeStateAndCaptureAbortReason`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L205)
- [`shouldChangeStateCaptureAbortReasonAndAbortActiveListing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L219)
- [`abortIsANoOpIfSessionIsDone`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L236)
- [`abortShouldIgnoreAdditionalCalls`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L254)
- [`cleanTerminationCannotBeAborted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L273)
- [`cleanTerminationCanOverwritePreviousAbortMessage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L291)
- [`shouldLogWarningIfSessionIsAborted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L310)
- [`shouldNotLogWarningIfDisconnectedOrClosed`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L328)
- [`shouldAbortSessionIfPublicationCreationFails`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L342)
- [`shouldAbortSessionIfCounterCreationFails`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ControlSessionTest.java#L357)

#### CreateReplayPublicationSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java)

- [`shouldRetryPublicationCreationIfResourceTemporaryUnavailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java#L50)
- [`shouldAbortOnAnyOtherException`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java#L118)
- [`shouldDoNoWorkAfterAbortIsCalled`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java#L169)
- [`closeShouldRemovePublicationIfCreationIsStillInProgress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java#L198)
- [`closeIsANoOpIfPublicationWasNotCreated`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/CreateReplayPublicationSessionTest.java#L242)

#### DeleteSegmentsSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/DeleteSegmentsSessionTest.java)

- [`shouldComputeMaxDeletePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/DeleteSegmentsSessionTest.java#L37)
- [`shouldRemoveSessionUponClose`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/DeleteSegmentsSessionTest.java#L56)
- [`shouldStayInAwaitReplaysStopWhileReplaysAreInProgress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/DeleteSegmentsSessionTest.java#L77)
- [`shouldTransitionToDeleteFilesStateWhenReplaysStop`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/DeleteSegmentsSessionTest.java#L97)

#### ListRecordingByIdSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java)

- [`shouldSendDescriptor`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L67)
- [`shouldSendRecordingUnknownOnFirst`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L83)
- [`shouldSendRecordingUnknownOnInvalidRecordingId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L97)
- [`shouldRetrySendingDescriptorUntilSuccess`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L113)
- [`shouldSendRecordingDescriptorUnknownIfRecordingIsInvalidateBetweenRetries`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L135)
- [`shouldCloseActiveListing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingByIdSessionTest.java#L158)

#### ListRecordingsForUriSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java)

- [`shouldSendAllDescriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java#L74)
- [`shouldSend2Descriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java#L97)
- [`shouldSend2DescriptorsAndRecordingUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java#L121)
- [`shouldSendRecordingUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java#L145)
- [`shouldSendUnknownOnFirst`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsForUriSessionTest.java#L165)

#### ListRecordingsSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsSessionTest.java)

- [`shouldSendAllDescriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsSessionTest.java#L68)
- [`shouldSend2Descriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsSessionTest.java#L89)
- [`shouldSendTwoDescriptorsThenRecordingUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsSessionTest.java#L110)
- [`shouldSendRecordingUnknownOnFirst`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ListRecordingsSessionTest.java#L132)

#### RecordingSessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingSessionTest.java)

- [`shouldRecordFragmentsFromImage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingSessionTest.java#L132)

#### RecordingWriterTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java)

- [`initShouldOpenAFileChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L69)
- [`initThrowsIOExceptionIfItCannotOpenAFileChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L89)
- [`closeShouldCloseTheUnderlyingFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L102)
- [`onBlockThrowsNullPointerExceptionIfInitWasNotCalled`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L117)
- [`onBlockThrowsArchiveExceptionIfCurrentThreadWasInterrupted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L134)
- [`onBlockShouldWriteHeaderAndContentsOfTheNonPaddingFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L159)
- [`onBlockShouldWriteHeaderOfThePaddingFrameAndAdvanceFilePositionByThePaddingLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L199)
- [`onBlockShouldRollOverToTheNextSegmentFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L244)
- [`onBlockShouldComputeCrcUsingTheChecksumBuffer`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L304)
- [`onBlockShouldNotComputeCrcForThePaddingFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/RecordingWriterTest.java#L357)

#### ReplaySessionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java)

- [`verifyRecordingFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L196)
- [`shouldReplayPartialDataFromFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L256)
- [`shouldNotReplayPartialUnalignedDataFromFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L293)
- [`shouldReplayFullDataFromFile`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L318)
- [`shouldGiveUpIfPublishersAreNotConnectedAfterTimeout`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L356)
- [`shouldRevokePublicationWhenAborted`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L394)
- [`shouldClosePublicationRatherThanRevokeItWhenAbortedWithoutEndOfStream`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L410)
- [`shouldReplayFromActiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L426)
- [`shouldThrowArchiveExceptionIfCrcFails`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L511)
- [`shouldDoCrcForEachDataFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L545)
- [`shouldNotWritePaddingIfOfferBlockFails`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L615)
- [`shouldNotWritePaddingIfReplayLimitReached`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L638)
- [`shouldCalculateBlockSizeBasedOnFullFragments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/ReplaySessionTest.java#L665)

#### ChecksumsTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java)

- [`crc32`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L29)
- [`crc32c`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L37)
- [`newInstanceReturnsSameInstanceOfCrc32`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L45)
- [`newInstanceReturnsSameInstanceOfCrc32c`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L52)
- [`newInstanceThrowsNullPointerExceptionIfClassNameIsNull`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L59)
- [`newInstanceThrowsIllegalArgumentExceptionIfClassIsNotFound`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L66)
- [`newInstanceThrowsIllegalArgumentExceptionIfInstanceCannotBeCreated`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L74)
- [`newInstanceThrowsClassCastExceptionIfCreatedInstanceDoesNotImplementChecksumInterface`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L82)
- [`newInstanceCreatesANewInstanceOfTheSpecifiedClass`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/checksum/ChecksumsTest.java#L88)

#### AeronArchiveTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java)

- [`asyncConnectedShouldConcludeContext`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L74)
- [`asyncConnectedShouldCloseResourceInCaseOfExceptionUponStartup`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L89)
- [`shouldReleasePendingSubscriptionWhenClosedBeforeConnected`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L115)
- [`shouldReleasePendingPublicationWhenClosedBeforeConnected`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L151)
- [`shouldRetryAddingResourcesWhenResourceTemporarilyUnavailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L197)
- [`closeNotOwningAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L262)
- [`closeOwningAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L314)
- [`shouldClose`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L358)
- [`shouldReturnAssignedArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L376)
- [`shouldAddAUniqueSessionIdParameterToBothRequestAndResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L396)
- [`shouldNotAddASessionIdIfControlModeResponseIsSpecifiedOnTheResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L460)
- [`shouldAddDefaultUriParametersIfNotSpecified`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L498)
- [`shouldRejectInvalidRetryAttempts`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L539)
- [`maxRetryAttemptsDefaultValue`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L556)
- [`maxRetryAttemptsSystemProperty`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/AeronArchiveTest.java#L563)

#### ArchiveExceptionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/ArchiveExceptionTest.java)

- [`errorCodeAsString`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/ArchiveExceptionTest.java#L26)
- [`shouldHandlerUnknownErrorCodes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/ArchiveExceptionTest.java#L51)

#### PersistentSubscriptionContextTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java)

- [`canOnlyConcludeOnce`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L69)
- [`contextMustHaveAnArchiveContext`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L77)
- [`contextMustHaveRecordingId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L84)
- [`contextMustHaveLiveChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L91)
- [`contextMustHaveLiveStreamId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L99)
- [`contextMustHaveReplayChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L106)
- [`mustNotRejoinOnReplayChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L114)
- [`contextMustHaveReplayStreamId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L127)
- [`contextThrowsIfStartPositionIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L134)
- [`contextThrowsIfRecordingIdIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L141)
- [`contextCanBeCloned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L148)
- [`contextShouldCreateListenerIfNoneProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L164)
- [`contextShouldCreateStateCounterIfNoneProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L173)
- [`contextShouldCreateJoinDifferenceCounterIfNoneProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L182)
- [`contextShouldCreateLiveLeftCounterIfNoneProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L191)
- [`contextShouldCreateLiveJoinedCounterIfNoneProvided`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L200)
- [`replayAndControlChannelMediaTypesMustMatchWhenUsingResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/PersistentSubscriptionContextTest.java#L209)

#### ReplayMergeTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/ReplayMergeTest.java)

- [`shouldRejectReplayDestinationWithoutEndpoint`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/client/ReplayMergeTest.java#L30)

#### ArchiveControlBinaryRendererTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java)

- [`renderCloseSession`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L75)
- [`renderStartRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L87)
- [`renderStartRecording2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L106)
- [`renderStopRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L126)
- [`renderReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L141)
- [`renderStopReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L162)
- [`renderListRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L176)
- [`renderListRecordingsForUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L191)
- [`renderListRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L211)
- [`renderExtendRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L225)
- [`renderExtendRecording2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L245)
- [`renderRecordingPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L266)
- [`renderTruncateRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L281)
- [`renderStopRecordingSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L297)
- [`renderStopRecordingByIdentity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L312)
- [`renderStopPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L327)
- [`renderFindLastMatchingRecord`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L341)
- [`renderListRecordingSubscriptions`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L362)
- [`renderStartBoundedReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L385)
- [`renderStopAllReplays`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L408)
- [`renderReplicate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L422)
- [`renderReplicate2`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L443)
- [`renderStopReplication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L469)
- [`renderStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L483)
- [`renderDetachSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L497)
- [`renderDeleteDetachedSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L511)
- [`renderPurgeSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L526)
- [`renderAttachSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L541)
- [`renderMigrateSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L555)
- [`renderAuthConnect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L570)
- [`renderKeepAlive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L590)
- [`renderTaggedReplicate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L603)
- [`renderPurgeRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L626)
- [`renderControlResponse`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L640)
- [`renderRecordingSignal`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L660)
- [`renderUnknownCommand`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L680)
- [`renderDoesNotThrowWhenBufferIsShort`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveControlBinaryRendererTest.java#L689)

#### ArchiveEventCodeTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java)

- [`getCodeById`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L30)
- [`getShouldThrowIllegalArgumentExceptionIfIdIsUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L37)
- [`getCodeByTemplateId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L44)
- [`toEventCodeIdComputesEventId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L59)
- [`fromEventCodeIdLooksUpEventCode`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L66)
- [`fromEventCodeIdThrowsIllegalArgumentExceptionIfCodeIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventCodeTest.java#L73)

#### ArchiveEventEnablementTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventEnablementTest.java)

- [`shouldLogConfiguredEvents`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/ArchiveEventEnablementTest.java#L65)

#### CborArchiveTracerTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java)

- [`logUsesTheArchiveAdminTagAndTheBufferViewSubRange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L70)
- [`logTruncatesAnOversizedBufferSinceAllowTruncateIsSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L93)
- [`logControlResponseUsesTheFixedEventCodeAndTheArchiveAdminTag`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L109)
- [`logRecordingSignalUsesTheFixedEventCodeAndTheArchiveAdminTag`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L132)
- [`logReplaySessionStateChange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L150)
- [`logPersistentSubscriptionStateChange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L175)
- [`logPersistentSubscriptionJoinedLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L197)
- [`logPersistentSubscriptionLeftLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L216)
- [`logRecordingSessionStateChange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L233)
- [`logReplicationSessionStateChange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L252)
- [`logControlSessionStateChange`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L273)
- [`logReplicationSessionDone`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L291)
- [`logReplaySessionError`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L313)
- [`logCatalogResize`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/CborArchiveTracerTest.java#L327)

#### GenericLoggingTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/GenericLoggingTest.java)

- [`shouldRoundTripEveryLoggerMethod`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/logging/GenericLoggingTest.java#L33)

#### RecordingPosTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/status/RecordingPosTest.java)

- [`allocateMaxKeyAndLabel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/status/RecordingPosTest.java#L41)
- [`allocateShouldAlignLabelByFourBytes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/status/RecordingPosTest.java#L106)
- [`shouldFindByRecordingIdAndArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/status/RecordingPosTest.java#L162)
- [`shouldFindBySessionIdAndArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/java/io/aeron/archive/status/RecordingPosTest.java#L192)

### Java Archive system tests

162 declarations across 23 files.

#### ArchiveAbandonedClientTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAbandonedClientTest.java)

- [`test`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAbandonedClientTest.java#L85)

#### ArchiveAuthenticationTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java)

- [`shouldBeAbleToRecordWithDefaultCredentialsAndAuthenticator`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java#L91)
- [`shouldBeAbleToRecordWithAuthenticateOnConnectRequestWithCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java#L101)
- [`shouldBeAbleToRecordWithAuthenticateOnChallengeResponse`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java#L154)
- [`shouldNotBeAbleToConnectWithRejectOnConnectRequest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java#L215)
- [`shouldNotBeAbleToConnectWithRejectOnChallengeResponse`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveAuthenticationTest.java#L275)

#### ArchiveDeleteAndRestartTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveDeleteAndRestartTest.java)

- [`recordAndReplayExclusivePublication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveDeleteAndRestartTest.java#L103)

#### ArchiveListRecordingsTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveListRecordingsTest.java)

- [`shouldFilterByChannelUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveListRecordingsTest.java#L99)
- [`shouldUpdateChannelForARecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveListRecordingsTest.java#L121)
- [`shouldFailToUpdateChannelForARecordingThatDoesntExist`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveListRecordingsTest.java#L153)
- [`shouldFailToUpdateChannelWhileARecordingListingIsRunning`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveListRecordingsTest.java#L182)

#### ArchiveLoggingSystemTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveLoggingSystemTest.java)

- [`archiveOperationsWithOversizedVarLengthValuesShouldNotBreakArchiveAndLogging`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveLoggingSystemTest.java#L86)

#### ArchiveReplayTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java)

- [`shouldNotErrorOnReplayThatHasAlreadyStopped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java#L110)
- [`shouldExitOnEmptyRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java#L141)
- [`shouldExitOnNonEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java#L184)
- [`shouldExitOnEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java#L243)
- [`shouldNotExitWhenFollowingAnEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveReplayTest.java#L276)

#### ArchiveResponseClientFailuresTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientFailuresTest.java)

- [`shouldTimeoutReplyTokenChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientFailuresTest.java#L96)
- [`shouldRemoveTokenOnAeronArchiveClose`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientFailuresTest.java#L158)

#### ArchiveResponseClientTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java)

- [`shouldReplayUsingUdpReplayChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L102)
- [`shouldReplayUsingIpcReplayChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L134)
- [`shouldBoundedReplayUsingResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L166)
- [`shouldStartReplayUsingResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L199)
- [`shouldStartReplayUsingResponseChannelInTheInvokerMode`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L243)
- [`shouldStartBoundedReplayUsingResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L304)
- [`shouldAsyncConnectUsingResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L352)
- [`shouldConnectUsingLocalIpcResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveResponseClientTest.java#L383)

#### ArchiveSystemTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveSystemTest.java)

- [`recordAndReplayExclusivePublication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveSystemTest.java#L212)
- [`replayExclusivePublicationWhileRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveSystemTest.java#L250)
- [`recordAndReplayConcurrentPublication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveSystemTest.java#L292)

#### ArchiveThreadAffinityTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadAffinityTest.java)

- [`shouldPinDedicatedArchiveThreadsToCpusetIndices`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadAffinityTest.java#L77)
- [`shouldPinSharedArchiveThreadToRawCpu`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadAffinityTest.java#L98)
- [`shouldPinDriverAndArchiveInArchivingMediaDriver`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadAffinityTest.java#L114)
- [`shouldRejectCpuClaimedByDriverWhenWarningsAreErrors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadAffinityTest.java#L137)

#### ArchiveThreadNamingTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadNamingTest.java)

- [`shouldHaveCorrectArchiveThreadNames`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveThreadNamingTest.java#L94)

#### ArchiveTruncateRecordingTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveTruncateRecordingTest.java)

- [`truncateRecordingShouldDeleteAllFilesWhenTruncatingToTheStartOfTheRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveTruncateRecordingTest.java#L130)
- [`truncateRecordingShouldDeleteAllFilesWhenTruncatingToZero`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveTruncateRecordingTest.java#L227)
- [`truncateRecordingShouldDeleteSegmentFilesPastPositionAndEraseAlreadyWrittenData`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveTruncateRecordingTest.java#L309)
- [`shouldTruncateRecordingWithConcurrentReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ArchiveTruncateRecordingTest.java#L422)

#### BasicArchiveTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java)

- [`shouldRecordThenReplayThenTruncate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L173)
- [`jumboRecordingDescriptorEndToEndTest`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L251)
- [`purgeRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L318)
- [`purgeRecordingFailsIfRecordingIsActive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L379)
- [`purgeRecordingFailsIfThereAreActiveReplays`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L439)
- [`shouldRecordReplayAndCancelReplayEarly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L502)
- [`shouldReplayRecordingFromLateJoinPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L544)
- [`shouldFindLastMatchingRecordingIdWithFullUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L582)
- [`shouldReturnNullValueWithFindLastMatchingRecordingIdDoesNotFindTheRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L614)
- [`shouldRecordThenBoundReplayWithCounter`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L648)
- [`shouldErrorReplayFileIoMaxLengthLessThanMtu`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L768)
- [`shouldNotListRecordingThatWasPurged`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L824)
- [`shakeListingAndPurgingRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L877)
- [`shouldStopReplayWithoutConsumingAnEntireRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L980)
- [`shouldStopAllReplaysWithoutConsumingAnEntireRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/BasicArchiveTest.java#L987)

#### CatalogWithJumboRecordingsAndGapsTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/CatalogWithJumboRecordingsAndGapsTest.java)

- [`listRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/CatalogWithJumboRecordingsAndGapsTest.java#L161)
- [`listRecordings`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/CatalogWithJumboRecordingsAndGapsTest.java#L191)
- [`listRecordingsForUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/CatalogWithJumboRecordingsAndGapsTest.java#L222)

#### DualReplayMergeTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/DualReplayMergeTest.java)

- [`shouldMergeTwoIndependentStreams`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/DualReplayMergeTest.java#L101)

#### ExtendRecordingTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ExtendRecordingTest.java)

- [`shouldExtendRecordingAndReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ExtendRecordingTest.java#L167)
- [`shouldTruncateAndExtendFromTheMiddleOfTheTerm`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ExtendRecordingTest.java#L256)
- [`shouldDisallowConcurrentExtendRecordingOperations`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ExtendRecordingTest.java#L369)
- [`shouldRejectExtendRecordingAttemptIfRecordingSessionIsPresent`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ExtendRecordingTest.java#L453)

#### ManageRecordingHistoryTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java)

- [`shouldPurgeForStreamJoinedAtTheBeginning`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L126)
- [`shouldPurgeForLateJoinedStream`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L160)
- [`shouldDetachThenAttachFullSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L213)
- [`shouldDetachThenAttachWhenStartNotSegmentAligned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L248)
- [`shouldDeleteDetachedFullSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L287)
- [`shouldDeleteDetachedSegmentsWhenStartNotSegmentAligned`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L335)
- [`deleteDetachedSegmentsIsANoOpIfNoFilesWereDetached`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L385)
- [`shouldPurgeRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L429)
- [`shouldAttachSegmentsWhenFirstSegmentGapExceedsFileIoMaxLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ManageRecordingHistoryTest.java#L464)

#### MigrateSegmentsTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/MigrateSegmentsTest.java)

- [`shouldMigrateSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/MigrateSegmentsTest.java#L131)
- [`migrateSegmentsShouldThrow`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/MigrateSegmentsTest.java#L186)

#### ReplayMergeTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplayMergeTest.java)

- [`shouldMergeFromReplayToLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplayMergeTest.java#L177)

#### ReplicateRecordingTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java)

- [`shouldThrowExceptionWhenDstRecordingIdUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L223)
- [`shouldThrowExceptionWhenSrcRecordingIdUnknown`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L255)
- [`shouldReplicateStoppedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L280)
- [`shouldThrowExceptionLiveDestinationUsedWithResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L327)
- [`shouldThrowExceptionTagsUsedWithResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L343)
- [`shouldReplicateStoppedRecordingWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L359)
- [`shouldReplicateRecordingWithCustomSessionId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L401)
- [`shouldReplicateWithOlderVersion`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L450)
- [`shouldReplicateStoppedRecordingsConcurrently`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L497)
- [`shouldReplicateLiveWithoutMergingRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L551)
- [`shouldReplicateLiveRecordingAndStopAtSpecifiedPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L612)
- [`shouldReplicateMoreThanOnce`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L683)
- [`shouldHandleMultipleConcurrentReplicationsToSeveralArchives`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L756)
- [`shouldReplicateSyncedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L858)
- [`shouldReplicateLiveRecordingAndMerge`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L925)
- [`shouldReplicateLiveRecordingAndMergeBeforeDataFlows`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L986)
- [`shouldReplicateLiveRecordingAndMergeWhileFollowingWithTaggedSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1043)
- [`shouldReplicateStoppedRecordingWithFileIoMaxLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1126)
- [`shouldErrorReplicateIfFileIoMaxLengthIsLessThanMtu`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1182)
- [`shouldReplicateStoppedRecordingOverAnExistingTruncatedRecordingReplacingAllParameters`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1242)
- [`shouldReplicateLiveRecordingAndMergeIntoADestinationIpcOnlyArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1330)
- [`shouldHandleInvalidSrcEndpoint`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1430)
- [`shouldReplicateWithAuthentication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1453)
- [`shouldFailReplicationWithUsefulErrorWithChallengeResponseAuthentication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ReplicateRecordingTest.java#L1512)

#### ValidationTests.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ValidationTests.java)

- [`shouldRejectExtendRecordingRequestIfTruncationIsInProgress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ValidationTests.java#L125)
- [`shouldRejectExtendRecordingSessionIfTruncateIsInProgress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ValidationTests.java#L195)
- [`shouldRejectDeleteAttemptIfAnotherOneInProgress`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/ValidationTests.java#L260)

#### AsyncAeronArchiveTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/AsyncAeronArchiveTest.java)

- [`test`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/AsyncAeronArchiveTest.java#L136)
- [`shouldAllowToStopReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/AsyncAeronArchiveTest.java#L251)
- [`shouldCloseItselfIfErrorIsTerminal`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/AsyncAeronArchiveTest.java#L284)

#### PersistentSubscriptionTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java)

- [`shouldDropFromLiveBackToReplayThenJoinLiveAgain`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L231)
- [`shouldReplayOverConfiguredChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L338)
- [`shouldConsumeLiveOverConfiguredChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L394)
- [`shouldAssembleMessages`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L433)
- [`shouldReplayFromRecordingStartPositionWhenStartingFromStart`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L463)
- [`shouldReplayFromSpecificMidRecordingPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L500)
- [`shouldErrorIfStartPositionIsBeforeRecordingStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L533)
- [`shouldErrorIfStartPositionIsAfterStopPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L564)
- [`shouldErrorIfStartPositionIsAfterRecordingLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L594)
- [`shouldErrorWhenStartPositionDoesNotAlignWithFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L621)
- [`shouldStartFromLiveWhenThereIsNoDataToReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L647)
- [`shouldNotReplayOldMessagesWhenStartingFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L679)
- [`canJoinALiveStreamAtTheBeginning`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L714)
- [`shouldRetryAndRecoverWhenLiveIsNotAvailableDuringStartUp`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L746)
- [`shouldRejoinLiveEvenIfNoFragmentsHaveBeenConsumedAfterJoiningFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L802)
- [`shouldRetryAndRecoverWhenArchiveIsNotAvailableDuringStartUp`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L867)
- [`canStartFromLiveWhenRecordingHasStopped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L912)
- [`canStartAtRecordingStopPositionWhenLiveHasNotAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L944)
- [`shouldRecoverWhenThePersistentPublicationIsRestartedWhileOnLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L978)
- [`shouldRecoverWhenThePersistentPublicationIsRestartedDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1034)
- [`fallbackFromLiveFailsWhenRecordingStoppedBeforeLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1090)
- [`shouldCatchUpWhenStartingAtStopPositionAndRecordingResumes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1130)
- [`shouldCatchUpWhenStartingAtStopPositionOfExtendedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1186)
- [`shouldHandOffToLiveWhenReplayCatchesUpAtPublisherJoinPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1232)
- [`shouldReplayAndCatchUpWhenExtendedRecordingIsAheadOfLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1305)
- [`shouldRefreshAndReplayWhenLiveAheadOfStopPositionAfterResume`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1420)
- [`shouldReplayExistingRecordingThenJoinLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1512)
- [`canSwitchFromReplayToLiveWhenLivePositionIsAheadOfReplayPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1604)
- [`shouldHandleReplayBeingAheadOfLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1704)
- [`canJoinLiveWhenLiveAndReplayAreAdvancing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1770)
- [`canJoinLiveInTheMiddleOfAFragmentedMessage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1897)
- [`shouldStartFromStoppedRecordingAndJoinLiveWhenLiveHasNotAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L1978)
- [`shouldJoinLiveUponReachingEndOfRecordingWhenLiveBecomesAvailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2017)
- [`shouldStartFromStoppedRecordingAndErrorWhenLiveHasAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2078)
- [`shouldStayOnReplayWhenLiveCannotConnect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2129)
- [`canFallbackToReplayAfterStartingFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2187)
- [`untetheredSpyCanFallbackToReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2280)
- [`cannotFallbackToReplayWhenRecordingHasStoppedAtAnEarlierPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2345)
- [`cannotFallbackToReplayWhenRecordingHasBeenRemoved`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2412)
- [`shouldReconnectToTheArchiveAfterArchiveRestart`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2480)
- [`shouldRecoverFromArchiveRestartDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2564)
- [`shouldContinueConsumingFromLiveWhileArchiveIsUnavailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2649)
- [`canFallbackToReplayInTheMiddleOfAFragmentedMessage`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2685)
- [`shouldReceiveAllMessagesWithModerateReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2767)
- [`shouldReceiveAllMessagesWithHeavyReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2775)
- [`shouldTransitionToLiveThroughLossyReplayWhilePublishing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2784)
- [`shouldReceiveAllMessagesWithLossOnLiveChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2874)
- [`anUntetheredPersistentSubscriptionCanFallBehindATetheredSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2923)
- [`shouldErrorIfRecordingDoesNotExist`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L2981)
- [`shouldErrorIfRecordingStreamDoesNotMatchLiveStream`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3001)
- [`shouldFailIfLiveStreamPositionGoesBackwards`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3027)
- [`shouldRecoverFromReplayChannelNetworkProblems`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3061)
- [`shouldRecoverFromLiveChannelNetworkProblems`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3068)
- [`shouldNotUseStaleNextLivePositionAfterRefreshFromAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3076)
- [`shouldCloseArchiveConnectionOnFailureInCaseApplicationKeepsPolling`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3347)
- [`shouldNotRequireEventListener`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3368)
- [`shouldCreateOwnAeronInstanceWhenNotSupplied`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3381)
- [`shouldNotCloseSuppliedAeronInstance`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-system-tests/src/test/java/io/aeron/archive/client/PersistentSubscriptionTest.java#L3410)

### C Archive client tests

195 declarations across 7 files.

#### aeron_archive_async_client_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_client_test.cpp)

- [`AeronArchiveAsyncClientTest.testAeronArchiveAsyncClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_client_test.cpp#L503)
- [`AeronArchiveAsyncClientTest.shouldAllowToStopReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_client_test.cpp#L632)
- [`AeronArchiveAsyncClientTest.shouldCloseItselfIfErrorIsTerminal`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_client_test.cpp#L701)

#### aeron_archive_async_connect_leak_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_connect_leak_test.cpp)

- [`ArchiveAsyncConnectLeakTest.shouldNotLeakPendingAsyncOpsOnDelete`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_async_connect_leak_test.cpp#L101)

#### aeron_archive_persistent_subscription_context_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp)

- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfArchiveContextNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L32)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfRecordingIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L47)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfLiveChannelNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L67)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfLiveStreamIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L87)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfReplayChannelNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L107)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfReplayStreamIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L127)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfStartPositionIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L147)
- [`AeronArchivePersistentSubscriptionContextTest.shouldFailIfRecordingIdIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L168)
- [`AeronArchivePersistentSubscriptionContextTest.shouldRejectNullListener`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L188)
- [`AeronArchivePersistentSubscriptionContextTest.testValidContextWithExternalAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L198)
- [`AeronArchivePersistentSubscriptionContextTest.testValidContextWithOwnedAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L223)
- [`ReplayAndControlChannelsTest.replayAndControlChannelMediaTypesMustMatchWhenUsingResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_context_test.cpp#L261)

#### aeron_archive_persistent_subscription_resilience_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp)

- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverFromArchiveRestartDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L837)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldContinueConsumingFromLiveWhileArchiveIsUnavailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L945)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRetryAndRecoverWhenArchiveIsNotAvailableDuringStartUp`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1007)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldLeaveLiveWhenPublicationClosesAndDriverDies`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1115)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReconnectToTheArchiveAfterArchiveRestart`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1240)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldHandleReplayImageBecomingUnavailableDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1446)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldHandleReplayImageBecomingUnavailableDuringAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1451)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCloseArchiveConnectionOnFailureInCaseApplicationKeepsPolling`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L1456)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithModerateReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2004)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithHeavyReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2064)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTransitionToLiveThroughLossyReplayWhilePublishing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2122)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithLossOnLiveChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2199)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithLossOnBothChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2277)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverFromIntermittentReplayStreamLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2345)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldFallbackAndRecoverWhenLiveStreamExperiencesIntermittentLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2435)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithRuntimePartialReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2535)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldDeliverAllMessagesWhenLastReplayFrameBeforeCutoverIsLost`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2594)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldDeliverAllMessagesWhenFirstLiveFrameAfterJoinIsLost`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2651)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldDeliverFirstReplayFrameAfterFallbackFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2721)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTransitionToLiveWhenReplayFramesAreLostDuringAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2826)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldDeliverSingleMessageRecordingWithReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2908)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCatchupLiveGapDuringAttemptSwitchWithReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L2967)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverWhenLiveImageClosesDuringAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3050)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReportDeadlineBreachAndRecoverWhenLiveImageIsDelayedByLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3129)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReceiveAllMessagesWithUncontrolledPollAndReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3230)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCatchupLiveGapWithUncontrolledPollAndReplayLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3290)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldStartFromLiveAndRecoverFromInitialLiveChannelLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3417)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldInvokeLiveCatchupHandlerWhenPublishingDuringAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3488)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverFromArchiveKillDuringLossyReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3580)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldDeliverMultiFragmentMessageAcrossReplayImageCloseMidReassembly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3664)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReplayOverResponseChannelWithLoss`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3756)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldUpdateUserProvidedCountersDuringLossInducedTransitions`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3820)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverFromArchiveKillDuringAwaitListRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3914)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRecoverFromArchiveKillDuringResponseChannelSetup`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L3991)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTriggerMaxRecordedPositionTimeoutViaTimeoutManipulation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4088)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTriggerListRecordingTimeoutViaTimeoutManipulation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4164)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTriggerReplayTokenTimeoutViaTimeoutManipulation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4235)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTimeoutOnListRecordingAndReplayResponseWhenResponsesDropped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4325)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTimeoutOnReplayResponseSelectively`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4411)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTimeoutOnMaxRecordedPositionWhenResponsesDropped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4478)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTimeoutOnReplayTokenWhenResponsesDropped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4550)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldHitNotConnectedTimeoutBranchesViaTwoPhaseResponseDrop`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4632)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldTriggerLiveCatchupAbortByFreezingReplayDuringSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4728)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCatchupReplayToLiveDuringAttemptSwitch`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4843)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCancelPendingAsyncOpsOnCloseDuringReplaySubscriptionSetup`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L4967)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCancelPendingRequestPublicationOnCloseDuringResponseChannelSetup`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L5021)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReturnEarlyFromDisconnectCallbackWhenLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L5088)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldCancelPendingLiveSubscriptionOnCloseFromLiveEntry`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L5162)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldRefreshAndReplayWhenLiveAheadOfStopPositionAfterResume`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L5256)
- [`AeronArchivePersistentSubscriptionResilienceTest.shouldReplayAndCatchUpWhenExtendedRecordingIsAheadOfLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_resilience_test.cpp#L5452)

#### aeron_archive_persistent_subscription_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp)

- [`AeronArchivePersistentSubscriptionTest.shouldReleaseImagesUponClose`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L822)
- [`AeronArchivePersistentSubscriptionTest.shouldAutoAllocateCounters`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L858)
- [`AeronArchivePersistentSubscriptionTest.shouldUseUserProvidedCounters`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L916)
- [`AeronArchivePersistentSubscriptionTest.shouldNotCloseContextWhenOwnershipIsTransferredToCaller`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L979)
- [`AeronArchivePersistentSubscriptionReplayAndJoinLiveTest.shouldReplayExistingRecordingThenJoinLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1052)
- [`AeronArchivePersistentSubscriptionTest.shouldStartFromLiveWithNoInitialReplayIfRequested`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1142)
- [`AeronArchivePersistentSubscriptionTest.shouldStartFromLiveWhenThereIsNoDataToReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1194)
- [`AeronArchivePersistentSubscriptionTest.shouldReplayFromRecordingStartPositionWhenStartingFromStart`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1244)
- [`AeronArchivePersistentSubscriptionTest.shouldNotReplayOldMessagesWhenStartingFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1300)
- [`AeronArchivePersistentSubscriptionTest.shouldReplayFromSpecificMidRecordingPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1362)
- [`AeronArchivePersistentSubscriptionTest.shouldTransitionFromReplayToLiveWhileLiveIsAdvancing`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1425)
- [`AeronArchivePersistentSubscriptionCatchupTest.shouldCatchupOnReplayBeforeSwitchingToLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1504)
- [`AeronArchivePersistentSubscriptionTest.shouldDropFromLiveBackToReplayThenJoinLiveAgain`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1604)
- [`AeronArchivePersistentSubscriptionTest.shouldHandlePublisherStoppingWhileLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1777)
- [`AeronArchivePersistentSubscriptionTest.canFallbackToReplayAfterStartingFromLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1824)
- [`AeronArchivePersistentSubscriptionTest.shouldAssembleMessages`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L1978)
- [`AeronArchivePersistentSubscriptionReplayOverConfiguredChannelTest.shouldReplayOverConfiguredChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2060)
- [`AeronArchivePersistentSubscriptionSpyOnLiveTest.shouldReplayExistingRecordingThenSpyOnLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2139)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfRecordingDoesNotExist`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2222)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfRecordingStreamDoesNotMatchLiveStream`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2264)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfLiveStreamPositionGoesBackwards`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2308)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfStartPositionIsBeforeRecordingStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2365)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfStartPositionIsAfterStopPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2416)
- [`AeronArchivePersistentSubscriptionTest.shouldFailIfLiveChannelIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2466)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorWhenStartPositionDoesNotAlignWithFrame`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2506)
- [`AeronArchivePersistentSubscriptionTest.canStartAtRecordingStopPositionWhenLiveHasNotAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2551)
- [`AeronArchivePersistentSubscriptionTest.fallbackFromLiveFailsWhenRecordingStoppedBeforeLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2612)
- [`AeronArchivePersistentSubscriptionTest.startAtStopPositionFailsWhenLiveAheadAndRecordingDoesNotResume`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2679)
- [`AeronArchivePersistentSubscriptionTest.shouldCatchUpWhenStartingAtStopPositionOfExtendedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2783)
- [`AeronArchivePersistentSubscriptionTest.shouldRecoverWhenThePersistentPublicationIsRestartedDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2871)
- [`AeronArchivePersistentSubscriptionTest.shouldNotRequireEventListener`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2949)
- [`AeronArchivePersistentSubscriptionTest.shouldPropagateErrorCodeAndMessageToListener`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L2981)
- [`AeronArchivePersistentSubscriptionTest.shouldNotReportFailedDuringNormalOperation`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3018)
- [`AeronArchivePersistentSubscriptionTest.shouldErrorIfStartPositionIsAfterRecordingLivePosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3074)
- [`AeronArchivePersistentSubscriptionTest.canStartFromLiveWhenRecordingHasStopped`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3115)
- [`AeronArchivePersistentSubscriptionTest.shouldJoinLiveUponReachingEndOfRecordingWhenLiveBecomesAvailable`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3164)
- [`AeronArchivePersistentSubscriptionTest.cannotFallbackToReplayWhenRecordingHasStoppedAtAnEarlierPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3261)
- [`AeronArchivePersistentSubscriptionTest.cannotFallbackToReplayWhenRecordingHasBeenRemoved`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3338)
- [`AeronArchivePersistentSubscriptionTest.untetheredSpyCanFallbackToReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3429)
- [`AeronArchivePersistentSubscriptionTest.anUntetheredPersistentSubscriptionCanFallBehindATetheredSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3525)
- [`AeronArchivePersistentSubscriptionTest.aTetheredPersistentSubscriptionDoesNotFallBehindAnUntetheredSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3626)
- [`AeronArchivePersistentSubscriptionTest.shouldHandleReplayBeingAheadOfLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3703)
- [`AeronArchivePersistentSubscriptionTest.shouldCloseCleanlyDuringReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3800)
- [`AeronArchivePersistentSubscriptionTest.shouldCloseCleanlyDuringAwaitArchiveConnection`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3844)
- [`AeronArchivePersistentSubscriptionTest.shouldStayOnReplayWhenLiveCannotConnect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3870)
- [`AeronArchivePersistentSubscriptionTest.shouldStartFromStoppedRecordingAndJoinLiveWhenLiveHasNotAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L3952)
- [`AeronArchivePersistentSubscriptionTest.shouldStartFromStoppedRecordingAndErrorWhenLiveHasAdvanced`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4014)
- [`AeronArchivePersistentSubscriptionTest.shouldRetryAndRecoverWhenLiveIsNotAvailableDuringStartUp`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4115)
- [`AeronArchivePersistentSubscriptionTest.shouldCloseContextWhenClosingSubscriptionWithExternalAeronClient`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4265)
- [`AeronArchivePersistentSubscriptionTest.shouldCatchUpToLiveDuringAttemptSwitchWithControlledPoll`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4299)
- [`AeronArchivePersistentSubscriptionTest.shouldCatchUpToLiveDuringAttemptSwitchWithUncontrolledPoll`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4369)
- [`AeronArchivePersistentSubscriptionTest.shouldReplayAndSwitchToLiveWithUncontrolledPoll`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4441)
- [`AeronArchivePersistentSubscriptionAllReplayChannelTypesTest.shouldCloseCleanlyInDifferentStates`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_persistent_subscription_test.cpp#L4503)

#### aeron_archive_recording_pos_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_recording_pos_test.cpp)

- [`AeronArchiveRecordingPosTest.shouldFindRecordingPositionCounterInEverySlotIncludingTheLast`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_recording_pos_test.cpp#L105)
- [`AeronArchiveRecordingPosTest.shouldGetSourceIdentity`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_recording_pos_test.cpp#L139)
- [`AeronArchiveRecordingPosTest.shouldRejectNegativeSourceIdentityLength`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_recording_pos_test.cpp#L158)
- [`AeronArchiveRecordingPosTest.shouldLimitSourceIdentityToTheCounterKey`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_recording_pos_test.cpp#L180)

#### aeron_archive_test.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp)

- [`AeronCArchiveTest.shouldAsyncConnectToArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L709)
- [`AeronCArchiveTest.shouldAsyncConnectToArchiveWithPrebuiltAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L751)
- [`AeronCArchiveTest.shouldHandleNullCredentialsSupplier`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L807)
- [`AeronCArchiveTest.shouldHandleNullDataInTheEncodedCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L838)
- [`AeronCArchiveTest.shouldConnectToArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L872)
- [`AeronCArchiveTest.shouldConnectToArchiveWithPrebuiltAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L902)
- [`AeronCArchiveTest.shouldConnectToArchiveAndCallInvoker`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L950)
- [`AeronCArchiveTest.shouldConnectFromTwoClientsUsingIpc`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L986)
- [`AeronCArchiveTest.shouldObserveErrorOnBadDataOnControlResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1051)
- [`AeronCArchiveTest.shouldCallErrorHandlerOnError`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1100)
- [`AeronCArchiveTest.shouldRecordPublicationAndFindRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1138)
- [`AeronCArchiveTest.shouldRecordPublicationAndTryStopById`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1231)
- [`AeronCArchiveTest.shouldRecordThenReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1316)
- [`AeronCArchiveTest.shouldRecordThenBoundedReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1424)
- [`AeronCArchiveTest.shouldRecordThenReplayThenTruncate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1528)
- [`AeronCArchiveTest.shouldRecordAndCancelReplayEarly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1652)
- [`AeronCArchiveTest.shouldRecordAndCancelReplayEarlyWithExclusivePublication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1735)
- [`AeronCArchiveTest.shouldGetStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1811)
- [`AeronCArchiveTest.shouldReplayRecordingFromLateJoinPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1853)
- [`AeronCArchiveTest.shouldListRegisteredRecordingSubscriptions`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L1910)
- [`AeronCArchiveTest.shouldMergeFromReplayToLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2023)
- [`AeronCArchiveTest.shouldFailForIncorrectInitialCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2218)
- [`AeronCArchiveTest.shouldBeAbleToHandleBeingChallenged`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2235)
- [`AeronCArchiveTest.shouldExceptionForIncorrectChallengeCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2256)
- [`AeronCArchiveTest.shouldPurgeStoppedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2275)
- [`AeronCArchiveTest.shouldReadRecordingDescriptor`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2362)
- [`AeronCArchiveTest.shouldFindMultipleRecordingDescriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2407)
- [`AeronCArchiveTest.shouldFindRecordingDescriptorForUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2481)
- [`AeronCArchiveTest.shouldReadJumboRecordingDescriptor`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2576)
- [`AeronCArchiveTest.shouldRecordReplicateThenReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2654)
- [`AeronCArchiveParamTest.shouldRecordReplicateThenStop`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2788)
- [`AeronCArchiveTest.shouldRecordReplicateTwice`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L2907)
- [`AeronArchiveNoArchiveTest.shouldInitializeContextWithDefaultValues`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3047)
- [`AeronArchiveNoArchiveTest.shouldInitializeContextWithValuesSpecifiedViaEnvironment`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3075)
- [`AeronArchiveNoArchiveTest.shouldFailWithErrorIfControlRequestChannelIsNotDefined`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3132)
- [`AeronArchiveNoArchiveTest.shouldFailWithErrorIfControlResponseChannelIsNotDefined`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3143)
- [`AeronArchiveNoArchiveTest.shouldFailWithErrorIfRetryAttemptsIsZero`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3156)
- [`AeronArchiveNoArchiveTest.shouldFailWithErrorIfAeronClientFailsToConnect`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3172)
- [`AeronArchiveNoArchiveTest.shouldApplyDefaultParametersToRequestAndResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3188)
- [`AeronArchiveNoArchiveTest.shouldNotApplyDefaultParametersToRequestAndResponseChannelsIfTheyAreSetExplicitly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3248)
- [`AeronArchiveNoArchiveTest.shouldNotSetSessionIdOnControlRequestAndReponseChannelsIfControlModeResponseIsUsed`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3315)
- [`AeronArchiveNoArchiveTest.shouldDuplicateContext`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3355)
- [`AeronArchiveNoArchiveTest.shouldResolveArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3411)
- [`AeronCArchiveTest.shouldConnectToArchiveWithResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3425)
- [`AeronCArchiveParamTest.shouldReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3446)
- [`AeronCArchiveParamTest.shouldReplayWithResponseChannelWhenControlResponseChannelIsNotAResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3500)
- [`AeronCArchiveParamTest.shouldBoundedReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3550)
- [`AeronCArchiveParamTest.shouldStartReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3630)
- [`AeronCArchiveParamTest.shouldStartBoundedReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3688)
- [`AeronCArchiveTest.shouldDisconnectAfterStopAllReplays`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3772)
- [`AeronCArchiveParamTest.shouldRecordAndExtend`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3843)
- [`AeronCArchiveTest.shouldPurgeSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L3975)
- [`AeronCArchiveTest.shouldDetachAndDeleteSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4044)
- [`AeronCArchiveTest.shouldDetachAndReattachSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4117)
- [`AeronCArchiveTest.shouldSetAeronClientName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4186)
- [`AeronCArchiveTest.shouldSendClientInfoToArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4198)
- [`AeronCArchiveTest.shouldUpdateChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4264)
- [`AeronCArchiveTest.shouldRejectReentractCallsDuringCallbacks`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4335)
- [`AeronCArchiveNoSetupTest.shouldNotHangClosingReplayMergeWhenUsingInvoker`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4414)
- [`AeronCArchiveNoSetupTest.shouldInvokeClientWhileWaitingWhenUsingInvoker`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4669)
- [`AeronCArchiveTest.shouldExitOnEmptyRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4760)
- [`AeronCArchiveTest.shouldExitOnNonEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4822)
- [`AeronCArchiveTest.shouldExitOnEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4902)
- [`AeronCArchiveTest.shouldNotExitWhenFollowingAnEmptyLiveRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L4941)
- [`AeronCArchiveTest.shouldRejectReplayMergeWhenReplayDestinationHasNoEndpoint`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5006)
- [`AeronArchiveClientNameTest.shouldSetClientName`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5040)
- [`AeronArchiveClientNameTest.shouldFailIfClientNameIsTooLong`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5051)
- [`AeronArchiveNoArchiveTest.shouldMapErrorCodes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5062)
- [`AeronArchiveNoArchiveTest.shouldNotMapActualErrorCodes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5083)
- [`AeronArchiveNoArchiveTest.shouldHaveErrorMessagesForArchiveErrorCodes`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5104)
- [`AeronCArchiveTest.shouldReleaseArchiveLockWhenPollingForRecordingSignalsFails`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5129)
- [`AeronArchiveNoArchiveTest.shouldFailContextConcludeIfClientInvokerFailsWithError`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/c/client/aeron_archive_test.cpp#L5190)

### C++ Archive wrapper tests

55 declarations across 3 files.

#### AeronArchiveWrapperTest.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp)

- [`AeronArchiveWrapperTest.shouldAsyncConnectToArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L451)
- [`AeronArchiveWrapperTest.shouldAsyncConnectToArchiveWithPrebuiltAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L468)
- [`AeronArchiveWrapperTest.shouldConnectToArchive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L490)
- [`AeronArchiveWrapperTest.shouldConnectToArchiveWithPrebuiltAeron`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L498)
- [`AeronArchiveWrapperTest.shouldConnectToArchiveAndCallInvoker`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L511)
- [`AeronArchiveWrapperTest.shouldObserveErrorOnBadDataOnControlResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L522)
- [`AeronArchiveWrapperTest.shouldRecordPublicationAndFindRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L548)
- [`AeronArchiveWrapperTest.shouldErrorStopRecordingWithUnknowSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L611)
- [`AeronArchiveWrapperTest.shouldErrorTryStopRecordingWithUnknowSubscription`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L627)
- [`AeronArchiveWrapperTest.shouldRecordPublicationAndTryStopById`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L643)
- [`AeronArchiveWrapperTest.shouldRecordThenReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L707)
- [`AeronArchiveWrapperTest.shouldRecordThenBoundedReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L773)
- [`AeronArchiveWrapperTest.shouldRecordThenReplayThenTruncate`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L853)
- [`AeronArchiveWrapperTest.shouldRecordAndCancelReplayEarly`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L931)
- [`AeronArchiveWrapperTest.shouldRecordAndCancelReplayEarlyWithExclusivePublication`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L986)
- [`AeronArchiveWrapperTest.shouldGetStartPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1041)
- [`AeronArchiveWrapperTest.shouldReplayRecordingFromLateJoinPosition`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1080)
- [`AeronArchiveWrapperTest.shouldListRegisteredRecordingSubscriptions`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1131)
- [`AeronArchiveWrapperTest.shouldMergeFromReplayToLive`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1209)
- [`AeronArchiveWrapperTest.shouldExceptionForIncorrectInitialCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1335)
- [`AeronArchiveWrapperTest.shouldBeAbleToHandleBeingChallenged`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1362)
- [`AeronArchiveWrapperTest.shouldExceptionForIncorrectChallengeCredentials`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1396)
- [`AeronArchiveWrapperTest.shouldPurgeStoppedRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1435)
- [`AeronArchiveWrapperTest.shouldReadRecordingDescriptor`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1501)
- [`AeronArchiveWrapperTest.shouldFindMultipleRecordingDescriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1537)
- [`AeronArchiveWrapperTest.shouldFindRecordingDescriptorForUri`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1587)
- [`AeronArchiveWrapperTest.shouldReadJumboRecordingDescriptor`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1649)
- [`AeronArchiveWrapperTest.shouldRecordReplicateThenReplay`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1713)
- [`AeronArchiveWrapperTest.shouldCatchErrorPollingForRecordingSignals`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1805)
- [`AeronArchiveWrapperTest.shouldSendReplicateRequestWithDefaultReplicationParams`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1846)
- [`AeronArchiveWrapperTest.shouldCatchErrorPollingForErrors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1866)
- [`AeronArchiveWrapperParamTest.shouldRecordReplicateThenStop`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L1907)
- [`AeronArchiveWrapperTest.shouldRecordReplicateTwice`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2012)
- [`AeronArchiveWrapperIdTest.shouldResolveArchiveId`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2115)
- [`AeronArchiveWrapperTest.shouldConnectToArchiveWithResponseChannels`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2127)
- [`AeronArchiveWrapperParamTest.shouldReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2135)
- [`AeronArchiveWrapperParamTest.shouldBoundedReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2165)
- [`AeronArchiveWrapperParamTest.shouldStartReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2213)
- [`AeronArchiveWrapperParamTest.shouldStartBoundedReplayWithResponseChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2255)
- [`AeronArchiveWrapperTest.shouldDisconnectAfterStopAllReplays`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2313)
- [`AeronArchiveWrapperParamTest.shouldRecordAndExtend`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2362)
- [`AeronArchiveWrapperTest.shouldPurgeSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2487)
- [`AeronArchiveWrapperTest.shouldDetachAndDeleteSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2546)
- [`AeronArchiveWrapperTest.shouldDetachAndReattachSegments`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2607)
- [`AeronArchiveWrapperTest.shouldUpdateChannel`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/AeronArchiveWrapperTest.cpp#L2662)

#### ArchiveContextWrapperTest.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/ArchiveContextWrapperTest.cpp)

- [`ArchiveContextWrapperTest.shouldReturnEmptyChannelsWhenNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/ArchiveContextWrapperTest.cpp#L41)
- [`ArchiveContextWrapperTest.shouldReturnChannelsThatWereSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/ArchiveContextWrapperTest.cpp#L50)

#### PersistentSubscriptionContextWrapperTest.cpp

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp)

- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfArchiveContextNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L34)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfRecordingIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L47)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfLiveChannelNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L64)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfLiveStreamIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L81)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfReplayChannelNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L99)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfReplayStreamIdNotSet`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L116)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfStartPositionIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L134)
- [`PersistentSubscriptionContextWrapperTest.shouldThrowIfRecordingIdIsInvalid`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/test/cpp_wrapper/PersistentSubscriptionContextWrapperTest.cpp#L152)

### Archive sample tests

5 declarations across 2 files.

#### RecordingDescriptorCollectorTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingDescriptorCollectorTest.java)

- [`shouldCollectPagesOfRecordingDescriptors`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingDescriptorCollectorTest.java#L47)
- [`shouldAllowUserToRetainDescriptorsToPreventReuse`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingDescriptorCollectorTest.java#L85)
- [`shouldShouldNotReuseDescriptorIfPoolSizeIsZero`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingDescriptorCollectorTest.java#L128)

#### RecordingReplicatorTest.java

[Pinned source](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingReplicatorTest.java)

- [`replicateAsNewRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingReplicatorTest.java#L146)
- [`replicateOverAnExistingRecording`](https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-samples/src/test/java/io/aeron/samples/archive/RecordingReplicatorTest.java#L168)
