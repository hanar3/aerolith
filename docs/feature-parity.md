# Feature parity

The baseline is Aeron 1.54.3. Except where M1 or M2 evidence is listed, rows are **planned** and Rust compatibility is **unverified**. Performance is **unmeasured**. The milestone is the proposed first implementation gate. Later gates add differential and performance evidence. Upstream symbols link through the pinned [server][server], [client][client], [schema][schema] and [test inventory](test-parity.md).

| Behavior | Upstream owner or contract | Test evidence to carry forward | Gate and open limits |
| --- | --- | --- | --- |
| Start, stop, find recording subscription | ArchiveConductor, ControlSessionAdapter, ListRecordingSubscriptionsSession | BasicArchiveTest, ArchiveSystemTest | M3/M5. Match duplicate starts and stop by subscription, channel or identity. |
| Local IPC, UDP spy and remote UDP | ArchiveConductor recording subscription setup, SourceLocation | BasicArchiveTest, ArchiveSystemTest | M3. Verify spying and image identity through both drivers. |
| Concurrent streams and multiple images | ArchiveConductor and RecordingSession | ArchiveSystemTest, RecordingSessionTest | M3. Check quotas and late image availability. |
| Extend recording | ArchiveConductor, Catalog.extendRecording | ExtendRecordingTest | M3/M6. Check exact position and replaced parameters after truncation. |
| Recording descriptors and IDs | Catalog, CatalogIndex, descriptor schema | Rust catalog tests and Java↔Rust handoff preserve IDs and descriptor values. | M2 local catalog implemented. M5 wire listing pending. |
| Recording writes and progress | RecordingSession, RecordingWriter, RecordingPos | RecordingSessionTest, RecordingWriterTest, RecordingPosTest | M3. Ordering with errors and archive shutdown. |
| Started, progress, stopped events and recording signals | RecordingEventsProxy, ControlResponseProxy, recording event/signal schema | BasicArchiveTest, ArchiveSystemTest, ReplicateRecordingTest | M3/M5. Verify each surface independently. |
| Data and padding frame parsing and segment-base arithmetic | Aeron FrameDescriptor and DataHeaderFlyweight, AeronArchive.segmentFileBasePosition | Checked layouts, geometry tests and decoder fuzzing | M1 foundation. Segment I/O and rollover tracked below. |
| Segment sizing, rollover and padding | RecordingWriter, Archive.Configuration | Rust storage test checks late join, sparse prefix, padding and rollover. Java replay checks Rust data and reserved value. | M2 positional storage implemented. M3 live image integration pending. |
| Sync levels and storage thresholds | Archive.Context, RecordingWriter, Catalog | Rust storage tests cover valid and invalid level pairs and sync-before-rollover sequence. | M2 filesystem sync modes implemented. Disk thresholds, power-loss validation and sync fault matrix pending. |
| Replay at a position, finite or open length | ReplaySession, ReplayParams | ReplaySessionTest, ArchiveReplayTest | M4. Include empty recording and exact boundaries. |
| Replay following active recording | ReplaySession, RecordingPos | ReplaySessionTest, ArchiveReplayTest | M4. Counter reuse and terminal catalog handoff. |
| Counter-bounded replay | ReplaySession, ReplayParams, bounded replay schema | ArchiveSystemTest, ReplaySessionTest | M4/M5. Detect unavailable or closed counters. |
| Concurrent replay, stop and backpressure | ArchiveConductor, ReplaySession, CreateReplayPublicationSession | ReplaySessionTest, CreateReplayPublicationSessionTest, ArchiveReplayTest | M4/M5. Preserve position through transient failure. |
| Update channel URI | UpdateChannelRequest, UpdateChannelSession, ArchiveConductor | ArchiveListRecordingsTest | M5. Verify descriptor URI changes and rejection while listing. |
| Dynamic response channels and replay tokens | control schema, ArchiveConductor, AeronArchive | ArchiveResponseClientTest, ArchiveResponseClientFailuresTest | M5. Validate URI correlation and token lifetime. |
| Replay merge | ReplayMerge, transport destinations | ReplayMergeTest, DualReplayMergeTest | M7. Separate client algorithm from server requirements. |
| Persistent subscriptions | PersistentSubscription in Java and C, replay/follow primitives | PersistentSubscriptionTest and C persistent subscription suites | M7/M8. Track API, state transitions and recovery separately. |
| Catalog listing and URI filters | ListRecordingByIdSession, ListRecordingsSession, ListRecordingsForUriSession | ArchiveListRecordingsTest and listing session tests | M5. Preserve correlation, cursors and limit semantics. |
| Catalog validation and growth | Catalog, CatalogView, CatalogIndex | Rust tests cover corruption, growth, variable descriptors, ID gaps and capacity. | M2 bounded modern layout implemented. Descriptor replacement and relocation pending. |
| Catalog and segment recovery | Catalog refresh/recoverStopOffset, ArchiveTool | Rust process-kill interop and tests for short tails, rollover failure and suspicious page straddles. | M2 basic startup recovery implemented. M6 offline repair and extended fault matrix pending. |
| Catalog migrations and format upgrades | ArchiveMigrationPlanner and steps 0–3, CatalogTool | ArchiveMigration_2_3Test and legacy fixtures | M6/M8. Enable versions only after fixture handoffs. |
| Truncate or purge recording | ArchiveConductor, DeleteSegmentsSession | ArchiveTruncateRecordingTest, ManageRecordingHistoryTest | M6. Active readers, signals and restart cleanup. |
| Detach, attach and delete segments | ArchiveConductor, DeleteSegmentsSession | ManageRecordingHistoryTest, DeleteSegmentsSessionTest | M6. Check detached names and exact first-segment rules. |
| Migrate recording segments | ArchiveConductor | MigrateSegmentsTest | M6. Verify compatible geometry and interrupted progress. |
| Checksums and corruption verification | checksum package, RecordingWriter, ReplaySession, ArchiveTool | ChecksumsTest, ReplaySessionTest, ArchiveToolTests | M2/M6. Distinguish catalog, segment and padding rules. |
| Mark file, open ownership and alternate directory | ArchiveMarkFile, Archive.Context | Rust owner test plus Java↔Rust stable active-owner rejection. | M2 colocated mark implemented. Alternate directory and simultaneous cross-runtime startup remain open. |
| Stopped, bounded and concurrent replication | ReplicationSession, ReplicationParams | ReplicateRecordingTest | M7. Mixed Java/Rust direction and explicit stop positions. |
| Live replication and merge | ReplicationSession, dynamic destinations, tagged subscriptions | ReplicateRecordingTest | M7. Response-channel restrictions and lag transitions. |
| Replication cancellation, credentials, signals and recovery | ReplicationSession, ArchiveConductor, ReplicationCredentialsSupplier | ReplicateRecordingTest, ArchiveAuthenticationTest | M7. Assert signals, errors and resource cleanup. |
| SBE requests and variant templates | Archive schema, ControlRequestDecoders, ArchiveProxy | Rust reference vectors for all current templates, versioned and malformed input cases. ControlSessionAdapterTest, ControlSessionAdapterV6Test and C client scenarios pending. | M1 binary foundation passes. M5 control behavior and live compatibility pending. |
| Connect, challenge, authz and session timeouts | ControlSession, ControlSessionAdapter, ArchiveConductor | ArchiveAuthenticationTest, ControlSessionTest, ArchiveAbandonedClientTest | M5. Preserve timeout and queue-full outcomes. |
| Response correlation and counters | ControlResponseProxy, ControlSessionCounter, AeronArchive, AsyncAeronArchive | AsyncAeronArchiveTest, AeronArchiveTest, ArchiveCountersTest | M5. Late replies, async close and disconnect. |
| Runtime modes, idle strategies, thread names and affinity | Archive.Context, SharedModeArchiveConductor, DedicatedModeArchiveConductor | ArchiveThreadNamingTest, ArchiveThreadAffinityTest, ArchiveContextTest | M3–M8. Validate actual work placement and teardown. |
| Config, process startup and shutdown | Archive, Archive.Context, ArchivingMediaDriver | ArchiveContextTest, ArchiveTest, ArchiveTests | M3/M8. External driver first; evaluate embedded lifecycle contract. |
| Operational metrics, logging and inspection | ArchiveCounters, logging package, ArchiveTool and CatalogTool | ArchiveCountersTest, ArchiveLoggingSystemTest, ArchiveToolCliTest | M6/M10. Prioritize observable counter parity and document logging interfaces. |
| Verify, repair, inspect and migrate archives | ArchiveTool, CatalogTool, RecordingReader | ArchiveToolTests, ArchiveToolCliTest | M6/M10. Separate offline mutation from read-only inspection. |

[server]: https://github.com/aeron-io/aeron/tree/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive
[client]: https://github.com/aeron-io/aeron/tree/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/java/io/aeron/archive/client
[schema]: https://github.com/aeron-io/aeron/blob/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/resources/archive/aeron-archive-codecs.xml
