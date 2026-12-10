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
import java.io.File;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.function.BooleanSupplier;

class ReplicationInterop {
    private static final int SOURCE_STREAM = 11;
    private static final int TARGET_STREAM = 10;
    private static final byte[] PAYLOAD = {'j', 'a', 'v', 'a'};

    private record Signal(long correlation, long recording, long position, RecordingSignal type) {}

    public static void main(String[] args) {
        boolean javaDestination = args.length == 3;
        String driver = args[0];
        String replayChannel = args[1];
        try (Archive ignored = javaDestination ? javaArchive(driver, args[2], replayChannel) : null;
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
                         signals.add(new Signal(correlation, recording, position, signal))))) {
                String source = "aeron:ipc";
                long full = destination.replicate(0, SOURCE_STREAM, source,
                    new ReplicationParams().replicationChannel(javaDestination ? replayChannel : "aeron:ipc"));
                long recording = completed(destination, signals, full, true);
                assertRecording(destination, recording, 65664);
                if (!javaDestination) {
                    long bounded = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).stopPosition(65600));
                    long partial = completed(destination, signals, bounded, false);
                    ensure(partial != recording, "bounded replication target ID");
                    assertRecording(destination, partial, 65600);
                    long resumed = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).dstRecordingId(partial));
                    ensure(completed(destination, signals, resumed, true) == partial, "resumed target ID");
                    assertRecording(destination, partial, 65664);
                    long interior = destination.replicate(0, SOURCE_STREAM, source,
                        new ReplicationParams().replicationChannel(replayChannel).stopPosition(65568));
                    await("invalid bounded frame position", () -> {
                        destination.pollForRecordingSignals();
                        return errors.stream().anyMatch(error -> error.correlationId() == interior &&
                            error.errorCode() == ArchiveException.INVALID_POSITION);
                    });
                    long intact = awaitSignal(destination, signals, interior, RecordingSignal.REPLICATE_END).recording();
                    assertRecording(destination, intact, 65536);
                    live(aeron, destination, signals, replayChannel);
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
