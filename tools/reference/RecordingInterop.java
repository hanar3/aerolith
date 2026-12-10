import io.aeron.Aeron;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.ExclusivePublication;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.codecs.RecordingSignal;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import java.util.ArrayList;
import java.util.List;
import java.util.HashSet;
import java.util.function.BooleanSupplier;
import org.agrona.concurrent.UnsafeBuffer;

class RecordingInterop {
    private static final int STREAM = 44;
    private static final byte[] PAYLOAD = {'j', 'a', 'v', 'a'};

    record Capture(long subscription, long recording, ExclusivePublication publication) {}
    record Signal(long recording, long subscription, long position, RecordingSignal kind) {}

    public static void main(String[] args) {
        List<Signal> signals = new ArrayList<>();
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context()
                 .aeron(aeron)
                 .controlRequestChannel("aeron:ipc")
                 .controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc")
                 .messageTimeoutNs(5_000_000_000L)
                 .recordingSignalConsumer((session, correlation, recording, subscription, position, kind) ->
                     signals.add(new Signal(recording, subscription, position, kind))))) {

            String ipc = "aeron:ipc?term-length=64k|mtu=1024";
            String udp = "aeron:udp?endpoint=127.0.0.1:" + args[1] + "|term-length=64k|mtu=1024";
            String spy = "aeron:udp?endpoint=127.0.0.1:" + args[2] + "|term-length=64k|mtu=1024";
            try (var subscriber = aeron.addSubscription(spy, STREAM)) {
                Capture[] captures = new Capture[4];
                try {
                    captures[0] = start(aeron, archive, ipc, SourceLocation.LOCAL);
                    captures[1] = start(aeron, archive, udp, SourceLocation.REMOTE);
                    captures[2] = start(aeron, archive, spy, SourceLocation.LOCAL);
                    captures[3] = startImage(aeron, archive, ipc, captures[0].subscription());

                    try {
                        archive.getStopPosition(Long.MAX_VALUE);
                        throw new IllegalStateException("unknown recording was accepted");
                    } catch (ArchiveException error) {
                        ensure(error.errorCode() == ArchiveException.UNKNOWN_RECORDING, "wrong unknown recording error");
                    }

                    try {
                        archive.startRecording(ipc, STREAM, SourceLocation.LOCAL);
                        throw new IllegalStateException("duplicate start was accepted");
                    } catch (ArchiveException error) {
                        ensure(error.errorCode() == ArchiveException.ACTIVE_SUBSCRIPTION, "wrong duplicate error");
                    }

                    for (int i = 0; i < captures.length; i++) {
                        Capture capture = captures[i];
                        ensure(capture.recording() == i, "unexpected recording ID");
                        var bytes = new UnsafeBuffer(PAYLOAD);
                        await("offer", () -> capture.publication().offer(bytes, 0, PAYLOAD.length) > 0);
                        await("recording position", () -> archive.getRecordingPosition(capture.recording()) == 64);
                        await("START signal", () -> {
                            archive.pollForRecordingSignals();
                            return signals.contains(new Signal(capture.recording(), capture.subscription(), 0, RecordingSignal.START));
                        });
                    }
                    var stopped = new HashSet<Long>();
                    for (Capture capture : captures) {
                        if (stopped.add(capture.subscription())) {
                            if (capture == captures[1]) archive.stopRecording(udp, STREAM);
                            else archive.stopRecording(capture.subscription());
                        }
                        await("stop position", () -> archive.getStopPosition(capture.recording()) == 64);
                        await("STOP signal", () -> {
                            archive.pollForRecordingSignals();
                            return signals.contains(new Signal(capture.recording(), capture.subscription(), 64, RecordingSignal.STOP));
                        });
                    }
                } finally {
                    for (Capture capture : captures) {
                        if (capture != null) capture.publication().close();
                    }
                }
            }

            String late = new ChannelUriStringBuilder().media("ipc").mtu(1024)
                .initialPosition(65472, 15, 65536).build();
            long lateSubscription = archive.startRecording(late, STREAM, SourceLocation.LOCAL, true);
            long recording;
            try (var publication = aeron.addExclusivePublication(late, STREAM)) {
                recording = recordingId(aeron, archive, publication, 65472);
                ensure(recording == 4, "late join recording ID");
                var bytes = new UnsafeBuffer(PAYLOAD);
                await("late join offer", () -> publication.offer(bytes, 0, PAYLOAD.length) == 65536);
                await("next term offer", () -> publication.offer(bytes, 0, PAYLOAD.length) == 65600);
                await("late join recording position", () -> archive.getRecordingPosition(recording) == 65600);
            }
            await("auto-stop position", () -> archive.getStopPosition(recording) == 65600);
            await("auto-stop signal", () -> {
                archive.pollForRecordingSignals();
                return signals.contains(new Signal(recording, lateSubscription, 65600, RecordingSignal.STOP));
            });
        }
    }

    private static Capture start(Aeron aeron, AeronArchive archive, String uri, SourceLocation source) {
        return startImage(aeron, archive, uri, archive.startRecording(uri, STREAM, source, false));
    }

    private static Capture startImage(Aeron aeron, AeronArchive archive, String uri, long subscription) {
        var publication = aeron.addExclusivePublication(uri, STREAM);
        try {
            return new Capture(subscription, recordingId(aeron, archive, publication, 0), publication);
        } catch (RuntimeException error) {
            publication.close();
            throw error;
        }
    }

    private static long recordingId(Aeron aeron, AeronArchive archive, ExclusivePublication publication, long start) {
        int[] counter = {-1};
        await("recording counter", () -> {
            counter[0] = RecordingPos.findCounterIdBySession(
                aeron.countersReader(), publication.sessionId(), archive.archiveId());
            return counter[0] >= 0 && aeron.countersReader().getCounterValue(counter[0]) == start;
        });
        return RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
    }

    private static void await(String operation, BooleanSupplier check) {
        long deadline = System.nanoTime() + 8_000_000_000L;
        while (!check.getAsBoolean()) {
            if (System.nanoTime() > deadline) throw new IllegalStateException("timed out during " + operation);
            Thread.onSpinWait();
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
