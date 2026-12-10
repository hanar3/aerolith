import io.aeron.Aeron;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.codecs.RecordingSignal;
import java.util.HashSet;

class HistoryInterop {
    public static void main(String[] args) {
        var signals = new HashSet<Long>();
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc").controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc").messageTimeoutNs(5_000_000_000L)
                 .recordingSignalConsumer((s, c, id, subscription, position, signal) -> {
                     if (signal == RecordingSignal.DELETE) {
                         ensure(id == 0 && subscription == -1 && position == -1, "DELETE fields");
                         signals.add(c);
                     }
                 }))) {
            long replay = archive.startReplay(0, 65472, 64, "aeron:ipc", 88);
            try {
                archive.detachSegments(0, 65536);
                throw new IllegalStateException("detach ignored the replay cursor");
            } catch (ArchiveException failure) {
                ensure(failure.errorCode() == ArchiveException.GENERIC, "detach error");
            }
            try {
                archive.purgeRecording(0);
                throw new IllegalStateException("purge ignored the replay cursor");
            } catch (ArchiveException failure) {
                ensure(failure.errorCode() == ArchiveException.ACTIVE_RECORDING, "purge error");
            }
            try {
                archive.truncateRecording(0, 65568);
                throw new IllegalStateException("interior position accepted");
            } catch (ArchiveException failure) {
                ensure(failure.errorCode() == ArchiveException.GENERIC, "interior position error");
            }

            try {
                archive.truncateRecording(0, 65537);
                throw new IllegalStateException("unaligned byte position accepted");
            } catch (ArchiveException failure) {
                ensure(failure.errorCode() == ArchiveException.INVALID_POSITION, "alignment error");
            }
            ensure(archive.getStopPosition(0) == 65664, "rejected truncation changed the stop");
            ensure(archive.truncateRecording(0, 65600) == 0, "truncate segment count");
            long correlation = archive.lastCorrelationId();
            long deadline = System.nanoTime() + 5_000_000_000L;
            while (!signals.contains(correlation)) {
                archive.pollForRecordingSignals();
                ensure(System.nanoTime() < deadline, "DELETE signal after truncate");
                Thread.onSpinWait();
            }
            archive.stopReplay(replay);
            ensure(archive.getStopPosition(0) == 65600, "truncate stop");
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
