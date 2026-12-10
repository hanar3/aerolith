import io.aeron.Aeron;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import org.agrona.concurrent.UnsafeBuffer;
import io.aeron.archive.Archive;
import io.aeron.archive.ArchiveThreadingMode;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.client.ReplicationParams;
import io.aeron.archive.codecs.RecordingSignal;
import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.util.concurrent.TimeUnit;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.function.BooleanSupplier;

class ReplicationInterop {
    private static final int SOURCE_STREAM = 11;
    private static final int TARGET_STREAM = 10;
    private static final byte[] PAYLOAD = {'j', 'a', 'v', 'a'};

    private record Signal(long correlation, long recording, long subscription, long position, RecordingSignal type) {}

    public static void main(String[] args) throws Exception {
        boolean javaDestination = args[2].equals("java");
        boolean remoteSource = args[2].equals("remote");
        String driver = args[0];
        String replayChannel = args[1];
        try (Archive ignored = javaDestination ? javaArchive(driver, args[3], replayChannel) : null;
             var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(driver))) {
            var signals = new ArrayList<Signal>();
            var errors = new ArrayList<ArchiveException>();
            try (var destination = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                     .controlRequestChannel("aeron:ipc").controlRequestStreamId(TARGET_STREAM)
                     .controlResponseChannel("aeron:ipc").messageTimeoutNs(10_000_000_000L)
                     .errorHandler(error -> {
                         if (error instanceof ArchiveException archiveError) errors.add(archiveError);
                         else throw new IllegalStateException(error);
                     })
                     .recordingSignalConsumer((session, correlation, recording, subscription, position, signal) ->
                         signals.add(new Signal(correlation, recording, subscription, position, signal))))) {
                String source = remoteSource ? args[3] : "aeron:ipc";
                String sourceResponse = remoteSource ? args[4] : "";
                long full = destination.replicate(0, SOURCE_STREAM, source,
                    new ReplicationParams().replicationChannel(javaDestination || remoteSource ? replayChannel : "aeron:ipc")
                        .srcResponseChannel(sourceResponse));
                long recording = completed(destination, signals, full, true);
                assertRecording(destination, recording, 65664);
                if (!javaDestination) {
                    long bounded = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).stopPosition(65600).srcResponseChannel(sourceResponse));
                    long partial = completed(destination, signals, bounded, false);
                    ensure(partial != recording, "bounded replication target ID");
                    assertRecording(destination, partial, 65600);
                    long resumed = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).dstRecordingId(partial).srcResponseChannel(sourceResponse));
                    ensure(completed(destination, signals, resumed, true) == partial, "resumed target ID");
                    assertRecording(destination, partial, 65664);
                    if (remoteSource) return;
                    long interior = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).stopPosition(65568));
                    await("invalid bounded frame position", () -> {
                        destination.pollForRecordingSignals();
                        return errors.stream().anyMatch(error -> error.correlationId() == interior &&
                            error.errorCode() == ArchiveException.INVALID_POSITION);
                    });
                    long intact = awaitSignal(destination, signals, interior, RecordingSignal.REPLICATE_END).recording();
                    assertRecording(destination, intact, 65536);
                    long tagged = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel("aeron:udp?endpoint=127.0.0.1:0")
                            .channelTagId(1201).subscriptionTagId(1202));
                    assertRecording(destination, completed(destination, signals, tagged, true), 65664);
                    long response = destination.replicate(0, SOURCE_STREAM, args[5],
                        new ReplicationParams().replicationChannel(args[3] + "|control-mode=response")
                            .srcResponseChannel(args[6]));
                    awaitSignal(destination, signals, response, RecordingSignal.REPLICATE_END);
                    ensure(errors.size() == 1, "response-mode replication error " + errors);
                    assertRecording(destination, completed(destination, signals, response, true), 65664);
                    live(aeron, destination, signals, replayChannel);
                    merge(aeron, destination, signals, errors, args);
                    long missing = destination.replicate(99_999, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel));
                    await("correlated unknown source", () -> {
                        destination.pollForRecordingSignals();
                        return errors.stream().anyMatch(error -> error.correlationId() == missing &&
                            error.errorCode() == ArchiveException.UNKNOWN_RECORDING);
                    });
                    awaitSignal(destination, signals, missing, RecordingSignal.REPLICATE_END);
                    ensure(errors.size() == 2, "unexpected asynchronous replication errors " + errors);
                }
            }
        }
    }

    private static void live(Aeron aeron, AeronArchive destination, List<Signal> signals, String replayChannel) {
        try (var source = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc").controlRequestStreamId(SOURCE_STREAM)
                 .controlResponseChannel("aeron:ipc?control-mode=response").messageTimeoutNs(5_000_000_000L))) {
            String channel = new ChannelUriStringBuilder().media("ipc").mtu(1024)
                .initialPosition(65472, 15, 65536).build();
            long subscription = source.startRecording(channel, 44, SourceLocation.LOCAL);
            try (var publication = aeron.addExclusivePublication(channel, 44)) {
                int[] counter = {-1};
                await("active source recording", () -> {
                    counter[0] = RecordingPos.findCounterIdBySession(
                        aeron.countersReader(), publication.sessionId(), source.archiveId());
                    return counter[0] >= 0;
                });
                long sourceId = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
                long cancelled = destination.replicate(sourceId, SOURCE_STREAM, "aeron:ipc",
                    new ReplicationParams().replicationChannel(replayChannel));
                long follows = destination.replicate(sourceId, SOURCE_STREAM, "aeron:ipc",
                    new ReplicationParams().replicationChannel(replayChannel));
                long bounded = destination.replicate(sourceId, SOURCE_STREAM, "aeron:ipc",
                    new ReplicationParams().replicationChannel(replayChannel).stopPosition(65600));
                long cancelledRecording = awaitSignal(destination, signals, cancelled, RecordingSignal.EXTEND).recording();
                long followsRecording = awaitSignal(destination, signals, follows, RecordingSignal.EXTEND).recording();
                long boundedRecording = awaitSignal(destination, signals, bounded, RecordingSignal.EXTEND).recording();
                ensure(RecordingPos.findCounterIdByRecording(
                    aeron.countersReader(), followsRecording, destination.archiveId()) >= 0,
                    "destination replica recording counter");
                var bytes = new UnsafeBuffer(PAYLOAD);
                await("first live publication offer", () -> publication.offer(bytes, 0, bytes.capacity(),
                    (buffer, offset, length) -> 777) == 65536);
                await("cancelled replica progress", () -> destination.getRecordingPosition(cancelledRecording) == 65536);
                destination.stopReplication(cancelled);
                ensure(completed(destination, signals, cancelled, false) == cancelledRecording, "cancelled target");
                ensure(!destination.tryStopReplication(cancelled), "cancelled replication still active");
                assertRecording(destination, cancelledRecording, 65536);

                await("second live publication offer", () -> publication.offer(bytes, 0, bytes.capacity(),
                    (buffer, offset, length) -> 777) == 65600);
                ensure(completed(destination, signals, bounded, false) == boundedRecording, "bounded live target");
                assertRecording(destination, boundedRecording, 65600);
                await("live replica reaches the source tail", () -> destination.getRecordingPosition(followsRecording) == 65600);
                source.stopRecording(subscription);
                ensure(completed(destination, signals, follows, true) == followsRecording, "followed target");
                assertRecording(destination, followsRecording, 65600);
            }
        }
    }

    private static void merge(Aeron aeron, AeronArchive destination, List<Signal> signals,
                              List<ArchiveException> errors, String[] args) throws Exception {
        String replay = args[7];
        String control = args[8].replace("endpoint=", "control=").substring("aeron:udp?".length());
        String live = args[4] + "|" + control;
        String recording = args[9] + "|" + control;
        String liveClient = args[10] + "|" + control;
        String livePersistent = "aeron:udp?endpoint=127.0.0.1:0|" + control;
        try (var source = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc").controlRequestStreamId(SOURCE_STREAM)
                 .controlResponseChannel("aeron:ipc").messageTimeoutNs(5_000_000_000L))) {
            String channel = "aeron:udp?" + control + "|control-mode=dynamic|mtu=1024|term-length=64k";
            long subscription = source.startRecording(recording, 45, SourceLocation.REMOTE);
            long[] recorded = {-1};
            int[] initialTerm = {0};
            Subscriber persistentLive = null;
            try (var publication = aeron.addExclusivePublication(channel, 45)) {
                int[] counter = {-1};
                await("active UDP source", () -> {
                    counter[0] = RecordingPos.findCounterIdBySession(
                        aeron.countersReader(), publication.sessionId(), source.archiveId());
                    return counter[0] >= 0;
                });
                long sourceId = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
                recorded[0] = sourceId;
                initialTerm[0] = publication.initialTermId();
                var bytes = new UnsafeBuffer(PAYLOAD);
                for (int i = 1; i <= 16; i++) offerAt(publication, bytes, i * 64);
                long replication = destination.replicate(sourceId, SOURCE_STREAM, "aeron:ipc",
                    new ReplicationParams().replicationChannel(replay).liveDestination(live));
                await("live merge starts", () -> {
                    destination.pollForRecordingSignals();
                    ensure(errors.size() == 1, "live replication error " + errors);
                    return signals.stream().anyMatch(s -> s.correlation() == replication &&
                        s.type() == RecordingSignal.EXTEND);
                });
                var extend = awaitSignal(destination, signals, replication, RecordingSignal.EXTEND);

                var merged = awaitSignal(destination, signals, replication, RecordingSignal.MERGE);
                awaitSignal(destination, signals, replication, RecordingSignal.REPLICATE_END);
                ensure(merged.recording() == extend.recording() && merged.position() == 1024,
                    "merge changed recording or position " + signals);
                ensure(!destination.tryStopReplication(replication), "merged replication still active");
                for (int i = 17; i <= 24; i++) offerAt(publication, bytes, i * 64);
                await("recording progresses after replication ended",
                    () -> destination.getRecordingPosition(merged.recording()) == 1536);
                try (var client = subscriber(args[11], args[0], "merge", Long.toString(sourceId),
                    "45", "512", Integer.toString(publication.sessionId()),
                    "aeron:udp?endpoint=127.0.0.1:0", liveClient, "2048")) {
                    ensure("MERGED 1536".equals(client.output.readLine()), "client replay merge at tail");
                    for (int i = 25; i <= 32; i++) offerAt(publication, bytes, i * 64);
                    client.checkExit();
                }
                await("final live replica position",
                    () -> destination.getRecordingPosition(merged.recording()) == 2048);
                destination.stopRecording(merged.subscription());
                await("merged recording stopped", () -> destination.getStopPosition(merged.recording()) == 2048);
                try (var receiver = destination.replay(merged.recording(), 0, 2048, "aeron:ipc", 94)) {
                    long[] position = {0};
                    await("complete merged recording payload", () -> {
                        receiver.poll((buffer, offset, length, header) -> {
                            var payload = new byte[length];
                            buffer.getBytes(offset, payload);
                            ensure(Arrays.equals(payload, PAYLOAD), "merged payload");
                            position[0] += 64;
                            ensure(header.position() == position[0] && header.reservedValue() == 777,
                                "merged frame position or reserved value");
                        }, 8);
                        return position[0] == 2048;
                    });
                }
                persistentLive = subscriber(args[11], args[0], "persistent-live", Long.toString(sourceId),
                    "45", "1536",
                    "aeron:udp?endpoint=127.0.0.1:0", livePersistent, "2816");
                ensure("MERGED 2048".equals(persistentLive.output.readLine()), "persistent live first merge");
            } finally {
                source.tryStopRecording(subscription);
            }
            await("source confirms stop", () -> source.getStopPosition(recorded[0]) == 2048);
            try (var recovery = persistentLive;
                 var client = subscriber(args[11], args[0], "persistent", Long.toString(recorded[0]),
                    "45", "512", "2048")) {
                ensure("EXHAUSTED 2048".equals(client.output.readLine()), "persistent replay cursor");
                client.checkExit();
                ensure("RECONNECTING 2048".equals(recovery.output.readLine()), "persistent live lost its image");
                String resumed = new ChannelUriStringBuilder(channel)
                    .initialPosition(2048, initialTerm[0], 65536).build();
                long extension = source.extendRecording(recorded[0], recording, 45, SourceLocation.REMOTE, true);
                try (var publication = aeron.addExclusivePublication(resumed, 45)) {
                    await("resumed live source", () -> source.getRecordingPosition(recorded[0]) == 2048);
                    var bytes = new UnsafeBuffer(PAYLOAD);
                    for (int i = 33; i <= 40; i++) offerAt(publication, bytes, i * 64);
                    String result = recovery.output.readLine();
                    ensure(("MERGED 2048".equals(result) || "MERGED 2560".equals(result)),
                        "persistent live second merge " + result);
                    for (int i = 41; i <= 44; i++) offerAt(publication, bytes, i * 64);
                    recovery.checkExit();
                } finally {
                    source.tryStopRecording(extension);
                }
            }
        }
    }

    private static Subscriber subscriber(String... args) throws Exception {
        var command = new ArrayList<String>(List.of(args));
        command.add(1, "--subscription-check");
        return new Subscriber(new ProcessBuilder(command).redirectError(ProcessBuilder.Redirect.INHERIT).start());
    }

    private static final class Subscriber implements AutoCloseable {
        private final Process process;
        private final BufferedReader output;

        Subscriber(Process process) {
            this.process = process;
            this.output = new BufferedReader(new InputStreamReader(process.getInputStream()));
        }

        void checkExit() throws InterruptedException {
            ensure(process.waitFor(18, TimeUnit.SECONDS) && process.exitValue() == 0, "subscriber failed");
        }

        @Override
        public void close() throws Exception {
            process.destroyForcibly();
            output.close();
        }
    }

    private static void offerAt(io.aeron.ExclusivePublication publication, UnsafeBuffer bytes, long position) {
        await("publication offer at " + position, () -> {
            long result = publication.offer(bytes, 0, bytes.capacity(), (buffer, offset, length) -> 777);
            if (result < 0) return false;
            ensure(result == position, "publication position");
            return true;
        });
    }

    private static Signal awaitSignal(AeronArchive archive, List<Signal> signals, long replication, RecordingSignal type) {
        await(type + " for " + replication, () -> {
            archive.pollForRecordingSignals();
            return signals.stream().anyMatch(s -> s.correlation() == replication && s.type() == type);
        });
        return signals.stream().filter(s -> s.correlation() == replication && s.type() == type)
            .findFirst().orElseThrow();
    }

    private static Archive javaArchive(String driver, String archiveDirectory, String channel) {
        return Archive.launch(new Archive.Context().aeronDirectoryName(driver)
            .archiveDir(new File(archiveDirectory)).controlChannelEnabled(false)
            .localControlChannel("aeron:ipc").localControlStreamId(TARGET_STREAM)
            .archiveClientContext(new AeronArchive.Context().controlResponseChannel("aeron:ipc"))
            .replicationChannel(channel).segmentFileLength(65536)
            .threadingMode(ArchiveThreadingMode.SHARED));
    }

    private static long completed(AeronArchive archive, List<Signal> signals, long replication, boolean synced) {
        awaitSignal(archive, signals, replication, RecordingSignal.REPLICATE_END);
        List<Signal> actual = signals.stream().filter(s -> s.correlation() == replication).toList();
        ensure(actual.stream().anyMatch(s -> s.type() == RecordingSignal.EXTEND), "EXTEND missing " + actual);
        ensure(actual.stream().anyMatch(s -> s.type() == RecordingSignal.SYNC) == synced, "unexpected SYNC " + actual);
        return actual.getLast().recording();
    }

    private static void assertRecording(AeronArchive archive, long recording, long stop) {
        await("replicated stop position", () -> archive.getStopPosition(recording) == stop);
        ensure(archive.getStartPosition(recording) == 65472, "replicated start position");
        try (var receiver = archive.replay(recording, -1, AeronArchive.REPLAY_ALL_AND_STOP, "aeron:ipc", 94)) {
            long[] position = {65472};
            await("replicated payload", () -> {
                receiver.poll((buffer, offset, length, header) -> {
                    var payload = new byte[length];
                    buffer.getBytes(offset, payload);
                    position[0] += 64;
                    ensure(Arrays.equals(payload, PAYLOAD), "payload bytes");
                    ensure(header.position() == position[0] && header.reservedValue() == 777, "frame fields");
                }, 8);
                return position[0] == stop;
            });
        }
    }

    private static void await(String operation, BooleanSupplier condition) {
        long deadline = System.nanoTime() + 12_000_000_000L;
        while (!condition.getAsBoolean()) {
            ensure(System.nanoTime() < deadline, "timed out during " + operation);
            Thread.yield();
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
