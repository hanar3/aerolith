import io.aeron.Aeron;
import io.aeron.AeronCounters;
import io.aeron.ChannelUri;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.Subscription;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import io.aeron.driver.status.StreamCounter;
import io.aeron.protocol.DataHeaderFlyweight;
import java.util.Arrays;
import java.util.function.BooleanSupplier;
import org.agrona.concurrent.UnsafeBuffer;

class ReplayInterop {
    private static final int RECORD_STREAM = 45;
    private static final byte[] PAYLOAD = {'j', 'a', 'v', 'a'};

    public static void main(String[] args) {
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc")
                 .controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc")
                 .messageTimeoutNs(5_000_000_000L))) {
            stopped(aeron, archive, String.format("aeron:udp?endpoint=127.0.0.1:%s", args[1]));
            active(aeron, archive);
            slowConsumer(aeron, archive);
        }
    }

    private static void stopped(Aeron aeron, AeronArchive archive, String udp) {
        // The M3 fixture stored two frames on opposite sides of a term boundary.
        try (var ipc = archive.replay(4, 65536, 64, "aeron:ipc", 81);
             var remote = archive.replay(4, -1, AeronArchive.REPLAY_ALL_AND_STOP, udp, 82)) {
            read(ipc, 65600, 0);
            read(remote, 65536, 0);
            read(remote, 65600, 0);
            await("finite IPC EOS", () -> ipc.imageCount() == 0 || ipc.imageAtIndex(0).isEndOfStream());
        }
        try {
            archive.startReplay(4, 65504, 64, "aeron:ipc", 81);
            throw new IllegalStateException("interior frame offset accepted");
        } catch (ArchiveException error) {
            ensure(error.errorCode() == ArchiveException.INVALID_POSITION, "wrong invalid position error");
        }

        try (var bound = aeron.addCounter(1_011, "aerolith replay limit")) {
            bound.setRelease(65536);
            long replay = archive.startBoundedReplay(4, -1, AeronArchive.REPLAY_ALL_AND_FOLLOW,
                bound.id(), "aeron:ipc", 83);
            try (var paused = subscribe(aeron, "aeron:ipc", 83, replay)) {
                read(paused, 65536, 0);
                bound.setRelease(65600);
                read(paused, 65600, 0);
            }
            archive.stopReplay(replay);
            archive.stopReplay(replay);
        }
    }

    private static void active(Aeron aeron, AeronArchive archive) {
        String channel = new ChannelUriStringBuilder().media("ipc").mtu(1024)
            .initialPosition(65504, 17, 65536).build();
        long subscription = archive.startRecording(channel, RECORD_STREAM, SourceLocation.LOCAL);
        try (var publication = aeron.addExclusivePublication(channel, RECORD_STREAM)) {
            int[] counter = {-1};
            await("new recording counter", () -> {
                counter[0] = RecordingPos.findCounterIdBySession(
                    aeron.countersReader(), publication.sessionId(), archive.archiveId());
                return counter[0] >= 0;
            });
            long recording = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
            ensure(archive.getRecordingPosition(recording) == 65504, "new recording position");

            String replayChannel = "aeron:ipc?linger=0";
            long replay = archive.startReplay(recording, -1, AeronArchive.REPLAY_ALL_AND_FOLLOW,
                replayChannel, 84);
            long cancelled = archive.startReplay(recording, -1, Long.MAX_VALUE, replayChannel, 85);
            try (var live = subscribe(aeron, replayChannel, 84, replay);
                 var explicitlyStopped = subscribe(aeron, replayChannel, 85, cancelled)) {
                await("empty live replay connection", live::isConnected);
                await("second live replay connection", explicitlyStopped::isConnected);
                var bytes = new UnsafeBuffer(PAYLOAD);
                await("publication rotation and first offer",
                    () -> publication.offer(bytes, 0, PAYLOAD.length, (buffer, offset, length) -> 777) == 65600);
                await("recording first frame", () -> archive.getRecordingPosition(recording) == 65600);
                read(live, 65600, 777);
                read(explicitlyStopped, 65600, 777);

                archive.stopReplay(cancelled);
                archive.stopReplay(cancelled);
                await("cancelled image close", () -> !explicitlyStopped.isConnected());

                await("offer after replay reaches tail",
                    () -> publication.offer(bytes, 0, PAYLOAD.length, (buffer, offset, length) -> 778) == 65664);
                await("recording second frame", () -> archive.getRecordingPosition(recording) == 65664);
                read(live, 65664, 778);

                byte[] fragmented = new byte[1500];
                for (int i = 0; i < fragmented.length; i++) fragmented[i] = (byte)(i % 251);
                var message = new UnsafeBuffer(fragmented);
                await("fragmented message offer", () -> publication.offer(message) == 67232);
                await("fragmented message recorded", () -> archive.getRecordingPosition(recording) == 67232);
                readFragment(live, fragmented, 0, 992, 66688, DataHeaderFlyweight.BEGIN_FLAG);
                readFragment(live, fragmented, 992, 508, 67232, DataHeaderFlyweight.END_FLAG);

                archive.stopRecording(subscription);
                await("final recording position", () -> archive.getStopPosition(recording) == 67232);
                await("open replay closes after recording stops",
                    () -> live.imageCount() == 0 || live.imageAtIndex(0).isEndOfStream());
            }
        }
    }

    private static Subscription subscribe(Aeron aeron, String channel, int stream, long replayId) {
        var uri = ChannelUri.parse(channel);
        uri.put("session-id", Integer.toString((int)replayId));
        return aeron.addSubscription(uri.toString(), stream);
    }

    private static void slowConsumer(Aeron aeron, AeronArchive archive) {
        final int count = 256;
        final int frameSize = 1024;
        final long end = (long)count * frameSize;
        String channel = new ChannelUriStringBuilder().media("ipc").mtu(frameSize)
            .termLength(65536).build();
        long subscription = archive.startRecording(channel, 46, SourceLocation.LOCAL);
        long recording;
        try (var publication = aeron.addExclusivePublication(channel, 46)) {
            int[] counter = {-1};
            await("bulk recording counter", () -> {
                counter[0] = RecordingPos.findCounterIdBySession(
                    aeron.countersReader(), publication.sessionId(), archive.archiveId());
                return counter[0] >= 0;
            });
            recording = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
            var message = new UnsafeBuffer(new byte[frameSize - DataHeaderFlyweight.HEADER_LENGTH]);
            for (int sequence = 0; sequence < count; sequence++) {
                message.putInt(0, sequence);
                await("bulk publication offer", () -> publication.offer(message) > 0);
            }
            await("bulk recording progress", () -> archive.getRecordingPosition(recording) == end);
            archive.stopRecording(subscription);
            await("bulk recording stop", () -> archive.getStopPosition(recording) == end);
        }

        long replay = archive.startReplay(recording, -1, AeronArchive.REPLAY_ALL_AND_STOP, "aeron:ipc", 86);
        try (var receiver = subscribe(aeron, "aeron:ipc", 86, replay)) {
            await("bulk replay connection", receiver::isConnected);
            var counters = aeron.countersReader();
            int[] posAndLimit = {-1, -1};
            counters.forEach((id, type, key, label) -> {
                if (key.getInt(StreamCounter.SESSION_ID_OFFSET) == (int)replay &&
                    key.getInt(StreamCounter.STREAM_ID_OFFSET) == 86) {
                    if (type == AeronCounters.DRIVER_PUBLISHER_POS_TYPE_ID) posAndLimit[0] = id;
                    if (type == AeronCounters.DRIVER_PUBLISHER_LIMIT_TYPE_ID) posAndLimit[1] = id;
                }
            });
            ensure(posAndLimit[0] >= 0 && posAndLimit[1] >= 0, "bulk replay publication counters");
            await("bulk replay fills its flow-control window", () -> {
                long position = counters.getCounterValue(posAndLimit[0]);
                long limit = counters.getCounterValue(posAndLimit[1]);
                return position > 0 && position >= limit && position < end;
            });

            int[] received = {0};
            await("bulk replay resumes after polling", () -> {
                receiver.poll((buffer, offset, length, header) -> {
                    ensure(buffer.getInt(offset) == received[0], "bulk replay sequence");
                    received[0]++;
                    ensure(header.position() == (long)received[0] * frameSize, "bulk replay position");
                }, 8);
                return received[0] == count;
            });
            await("bulk replay EOS", () -> receiver.imageCount() == 0 || receiver.imageAtIndex(0).isEndOfStream());
        }
    }

    private static void read(Subscription subscription, long position, long reservedValue) {
        await("replay fragment at position " + position, () -> subscription.poll((buffer, offset, length, header) -> {
            var bytes = new byte[length];
            buffer.getBytes(offset, bytes);
            ensure(Arrays.equals(bytes, PAYLOAD), "replay payload");
            ensure(header.position() == position, "replay position " + header.position() + " != " + position);
            ensure(header.reservedValue() == reservedValue, "replay reserved value");
        }, 1) == 1);
    }

    private static void readFragment(
        Subscription subscription, byte[] payload, int start, int size, long position, short flags) {
        await("replay fragment at position " + position, () -> subscription.poll((buffer, offset, length, header) -> {
            var bytes = new byte[length];
            buffer.getBytes(offset, bytes);
            ensure(length == size && Arrays.equals(bytes, Arrays.copyOfRange(payload, start, start + size)),
                "fragment payload");
            ensure(header.position() == position, "fragment position");
            ensure(Byte.toUnsignedInt(header.flags()) == flags, "fragment flags");
        }, 1) == 1);
    }

    private static void await(String operation, BooleanSupplier condition) {
        final long deadline = System.nanoTime() + 8_000_000_000L;
        while (!condition.getAsBoolean()) {
            if (System.nanoTime() > deadline) throw new IllegalStateException("timed out during " + operation);
            Thread.onSpinWait();
        }
    }

    private static void ensure(boolean condition, String message) {
        if (!condition) throw new IllegalStateException(message);
    }
}
