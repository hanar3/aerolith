import io.aeron.Aeron;
import io.aeron.FragmentAssembler;
import io.aeron.Publication;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import org.agrona.concurrent.UnsafeBuffer;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.function.BooleanSupplier;

/** Records and replays one ordered stream of synthetic market ticks. */
class TradingSimExample {
    private static final String CHANNEL = "aeron:ipc?term-length=64k|mtu=1024";
    private static final int STREAM = 4100;
    private static final int COUNT = 3;
    private static final ByteOrder ORDER = ByteOrder.LITTLE_ENDIAN;

    public static void main(String[] args) {
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]));
             var archive = AeronArchive.connect(new AeronArchive.Context()
                 .aeron(aeron).controlRequestChannel("aeron:ipc").controlRequestStreamId(10)
                 .controlResponseChannel("aeron:ipc"))) {
            long subscription = archive.startRecording(CHANNEL, STREAM, SourceLocation.LOCAL);
            long recording;
            long stop;
            try (var publication = aeron.addExclusivePublication(CHANNEL, STREAM)) {
                var counters = aeron.countersReader();
                int[] counter = {-1};
                await("recording ready", () -> {
                    counter[0] = RecordingPos.findCounterIdBySession(
                        counters, publication.sessionId(), archive.archiveId());
                    return counter[0] >= 0 && publication.isConnected();
                });
                recording = RecordingPos.getRecordingId(counters, counter[0]);
                var tick = new UnsafeBuffer(ByteBuffer.allocateDirect(16));
                for (long sequence = 0; sequence < COUNT; sequence++) {
                    tick.putLong(0, sequence, ORDER);
                    tick.putLong(8, 10_000 + sequence, ORDER);
                    await("publish tick", () -> {
                        long result = publication.offer(tick);
                        if (result == Publication.CLOSED || result == Publication.MAX_POSITION_EXCEEDED) {
                            throw new IllegalStateException("publication failed: " + result);
                        }
                        return result > 0;
                    });
                }
                stop = publication.position();
                await("archive reaches the last tick", () -> counters.getCounterValue(counter[0]) == stop);
                archive.stopRecording(subscription);
                await("catalog confirms stop", () -> archive.getStopPosition(recording) == stop);
            }

            long[] next = {0};
            long[] replayPosition = {0};
            try (var replay = archive.replay(recording, 0, stop, CHANNEL, STREAM + 1)) {
                var assembler = new FragmentAssembler((buffer, offset, length, header) -> {
                    if (length != 16 || buffer.getLong(offset, ORDER) != next[0] ||
                        buffer.getLong(offset + 8, ORDER) != 10_000 + next[0]) {
                        throw new IllegalStateException("unexpected market tick at " + next[0]);
                    }
                    System.out.printf("tick sequence=%d price_ticks=%d%n", next[0], 10_000 + next[0]);
                    next[0]++;
                    replayPosition[0] = header.position();
                });
                await("replay all ticks", () -> {
                    replay.poll(assembler, 8);
                    return next[0] == COUNT;
                });
            }
            if (replayPosition[0] != stop) throw new IllegalStateException("unexpected replay stop");
            System.out.printf("recording=%d stop_position=%d%n", recording, stop);
        }
    }

    private static void await(String operation, BooleanSupplier ready) {
        long deadline = System.nanoTime() + 10_000_000_000L;
        while (!ready.getAsBoolean()) {
            if (System.nanoTime() >= deadline) throw new IllegalStateException("timed out: " + operation);
            Thread.yield();
        }
    }
}
