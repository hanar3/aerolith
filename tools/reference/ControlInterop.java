import io.aeron.Aeron;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ReplayParams;
import io.aeron.archive.codecs.SourceLocation;
import java.util.ArrayList;
import java.util.List;

class ControlInterop {
    public static void main(String[] args) {
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc").controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc?control-mode=response")
                 .messageTimeoutNs(5_000_000_000L))) {
            var ids = new ArrayList<Long>();
            int descriptors = archive.listRecordings(0, 10, (s, c, id, ts, tt, start, stop,
                term, segment, size, mtu, session, stream, stripped, original, source) -> ids.add(id));
            ensure(descriptors == 5 && ids.equals(List.of(0L, 1L, 2L, 3L, 4L)), "descriptor range");
            descriptors = archive.listRecordingsForUri(0, 10, "aeron:ipc", 44, (s, c, id, ts,
                tt, start, stop, term, segment, size, mtu, session, stream, stripped, original, source) -> {
                    ensure(stream == 44 && original.contains("aeron:ipc"), "descriptor filter");
                });
            ensure(descriptors == 3, "descriptor filter count");
            ensure(archive.listRecording(Long.MAX_VALUE,
                (s, c, id, ts, tt, start, stop, term, segment, size, mtu, session, stream, stripped,
                    original, source) -> { throw new IllegalStateException("unexpected descriptor"); }) == 0,
                "unknown descriptor terminator");
            long subscription = archive.startRecording("aeron:ipc", 199, SourceLocation.LOCAL);
            ensure(archive.listRecordingSubscriptions(0, 5, "ipc", 199, true,
                (s, c, id, stream, channel) -> ensure(id == subscription && stream == 199
                    && channel.equals("aeron:ipc"), "subscription descriptor")) == 1, "subscription count");
            archive.stopRecording(subscription);
            try (var receiver = archive.replay(0, "aeron:ipc?control-mode=response", 89,
                new ReplayParams().position(0).length(64))) {
                long deadline = System.nanoTime() + 5_000_000_000L;
                while (receiver.poll((buffer, offset, length, header) -> {
                    ensure(length == 4 && buffer.getByte(offset) == 'j' && header.position() == 64,
                        "response-mode replay payload or position");
                }, 1) == 0) {
                    ensure(System.nanoTime() < deadline, "response-mode replay");
                    Thread.onSpinWait();
                }
            }
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
