import io.aeron.Aeron;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.codecs.RecordingSignal;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import java.util.HashSet;
import java.util.function.BooleanSupplier;
import org.agrona.concurrent.UnsafeBuffer;

class M6CompletionInterop {
    private static final int STREAM = 44;
    private static final byte[] PAYLOAD = {'j', 'a', 'v', 'a'};
    private static final String UPDATED = "aeron:ipc?alias=" + "rewritten".repeat(50) + "|term-length=64k";

    public static void main(String[] args) {
        var extensions = new HashSet<Long>();
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc").controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc").messageTimeoutNs(5_000_000_000L)
                 .recordingSignalConsumer((s, c, id, sub, p, signal) -> {
                     if (signal == RecordingSignal.EXTEND) {
                         ensure(id == 0 && p == 65664, "extension signal fields");
                         extensions.add(id);
                     }
                 }))) {
            if ("extend".equals(args[1])) {
                try {
                    archive.extendRecording(0, channel(65664), STREAM + 1, SourceLocation.LOCAL, false);
                    throw new IllegalStateException("mismatched stream accepted");
                } catch (ArchiveException error) {
                    ensure(error.errorCode() == ArchiveException.UNKNOWN_RECORDING, "extension stream error");
                }
                String channel = channel(65664);
                long sub = archive.extendRecording(0, channel, STREAM, SourceLocation.LOCAL, false);
                try (var publication = aeron.addExclusivePublication(channel, STREAM)) {
                    await("extension record counter", () -> positionCounter(aeron, archive, publication.sessionId()) >= 0);
                    await("EXTEND signal", () -> {
                        archive.pollForRecordingSignals();
                        return extensions.contains(0L);
                    });
                    offer(publication, 65728);
                    await("extension progress", () -> archive.getRecordingPosition(0) == 65728);
                    archive.stopRecording(sub);
                }
                archive.updateChannel(0, UPDATED);
                ensure(archive.listRecording(0, (s, c, id, ts, tt, start, stop, term, segment,
                    size, mtu, image, stream, stripped, original, source) -> {
                    ensure(start == 65472 && stop == 65728, "rewritten descriptor range");
                    ensure(original.equals(UPDATED) && stripped.equals(UPDATED.split("\\|")[0]),
                        "rewritten channels");
                }) == 1, "rewritten descriptor present");
                try (var replay = archive.replay(0, 65664, 64, "aeron:ipc", 87)) {
                    await("Rust checksummed replay", () -> replay.poll((buffer, offset, length, header) -> {
                        var data = new byte[length];
                        buffer.getBytes(offset, data);
                        ensure(java.util.Arrays.equals(data, PAYLOAD) &&
                            header.position() == 65728 && header.reservedValue() == 777,
                            "Rust checksummed replay contents");
                    }, 1) == 1);
                }
                return;
            }
            long source = record(aeron, archive, 65472, 65536);
            long destination = record(aeron, archive, 65536, 65600);
            ensure(source == 0 && destination == 1, "fixture recording IDs");
            ensure(archive.migrateSegments(source, destination) == 1, "migration segment count");
            ensure(archive.getStartPosition(source) == 65472 && archive.getStopPosition(source) == 65472,
                "empty source after migration");
            ensure(archive.getStartPosition(destination) == 65472 && archive.getStopPosition(destination) == 65600,
                "destination range after migration");
        }
    }

    private static long record(Aeron aeron, AeronArchive archive, long start, long end) {
        String channel = channel(start);
        long subscription = archive.startRecording(channel, STREAM, SourceLocation.LOCAL);
        try (var publication = aeron.addExclusivePublication(channel, STREAM)) {
            int[] counter = {-1};
            await("new recording counter", () -> {
                counter[0] = positionCounter(aeron, archive, publication.sessionId());
                return counter[0] >= 0;
            });
            long id = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
            offer(publication, end);
            await("recording progress", () -> archive.getRecordingPosition(id) == end);
            archive.stopRecording(subscription);
            return id;
        }
    }

    private static int positionCounter(Aeron aeron, AeronArchive archive, int session) {
        return RecordingPos.findCounterIdBySession(aeron.countersReader(), session, archive.archiveId());
    }

    private static String channel(long position) {
        return new ChannelUriStringBuilder().media("ipc").mtu(1024).initialPosition(position, 15, 65536).build();
    }

    private static void offer(io.aeron.ExclusivePublication publication, long end) {
        var bytes = new UnsafeBuffer(PAYLOAD);
        await("publication offer", () -> publication.offer(bytes, 0, bytes.capacity(),
            (buffer, offset, length) -> 777) == end);
    }

    private static void await(String operation, BooleanSupplier condition) {
        long deadline = System.nanoTime() + 8_000_000_000L;
        while (!condition.getAsBoolean()) {
            ensure(System.nanoTime() < deadline, "timed out during " + operation);
            Thread.onSpinWait();
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
