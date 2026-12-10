import io.aeron.Aeron;
import io.aeron.FragmentAssembler;
import io.aeron.archive.Archive;
import io.aeron.archive.ArchiveThreadingMode;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.archive.status.RecordingPos;
import org.agrona.concurrent.SleepingIdleStrategy;
import org.agrona.concurrent.UnsafeBuffer;

import java.io.File;
import java.nio.ByteBuffer;
import java.util.function.BooleanSupplier;

/** Shared Java workload for the reference and Rust archive services. */
class ArchiveThroughput {
    static final int CONTROL = 10;
    static final int STREAM = 42;
    static final int REPLAY = 43;
    static final int SEGMENT = 1024 * 1024;
    static final String IPC = "aeron:ipc?term-length=1m|mtu=1408";

    public static void main(String[] args) throws Exception {
        String driver = args[1];
        if (args[0].equals("serve")) {
            int sync = Integer.parseInt(args[3]);
            try (var archive = Archive.launch(new Archive.Context()
                    .aeronDirectoryName(driver).archiveDir(new File(args[2]))
                    .controlChannelEnabled(false).localControlChannel("aeron:ipc?term-length=64k")
                    .localControlStreamId(CONTROL).segmentFileLength(SEGMENT)
                    .fileSyncLevel(sync).catalogFileSyncLevel(sync).recordingEventsEnabled(false)
                    .replicationChannel("aeron:udp?endpoint=127.0.0.1:0")
                    .archiveClientContext(new AeronArchive.Context().controlResponseChannel("aeron:ipc"))
                    .threadingMode(ArchiveThreadingMode.SHARED)
                    .idleStrategySupplier(() -> new SleepingIdleStrategy(50_000)))) {
                System.out.println("READY");
                System.in.read();
            }
            return;
        }
        int count = Integer.parseInt(args[2]);
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(driver));
             var archive = AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
                 .controlRequestChannel("aeron:ipc?term-length=64k").controlRequestStreamId(CONTROL)
                 .controlResponseChannel("aeron:ipc?term-length=64k")
                 .messageTimeoutNs(20_000_000_000L))) {
            for (int i = 3; i < args.length; i++) {
                int payload = Integer.parseInt(args[i]);
                run(aeron, archive, payload, Math.min(2048, count), false);
                run(aeron, archive, payload, count, true);
            }
        }
    }

    private static void run(Aeron aeron, AeronArchive archive, int size, int count, boolean report) {
        long subscription = archive.startRecording(IPC, STREAM, SourceLocation.LOCAL);
        long recording;
        long position;
        long elapsed;
        long backpressure = 0;
        var bytes = new UnsafeBuffer(ByteBuffer.allocateDirect(size));
        bytes.setMemory(0, size, (byte) 0x55);
        try (var publication = aeron.addExclusivePublication(IPC, STREAM)) {
            var counters = aeron.countersReader();
            int[] counter = {-1};
            await(() -> {
                counter[0] = RecordingPos.findCounterIdBySession(counters, publication.sessionId(), archive.archiveId());
                return counter[0] >= 0 && publication.isConnected();
            });
            recording = RecordingPos.getRecordingId(counters, counter[0]);
            long start = System.nanoTime();
            long deadline = start + 120_000_000_000L;
            for (int sequence = 0; sequence < count; sequence++) {
                bytes.putLong(0, sequence);
                long result;
                while ((result = publication.offer(bytes)) < 0) {
                    if (result == io.aeron.Publication.BACK_PRESSURED) backpressure++;
                    if (System.nanoTime() >= deadline) throw new IllegalStateException("publish timeout");
                    Thread.onSpinWait();
                }
            }
            position = publication.position();
            await(() -> counters.getCounterValue(counter[0]) == position);
            elapsed = System.nanoTime() - start;
            archive.stopRecording(subscription);
        }
        // The stop command acknowledges the subscription before the recorder
        // necessarily publishes its final catalog position.
        await(() -> {
            long stopped = archive.getStopPosition(recording);
            if (stopped == AeronArchive.NULL_POSITION) return false;
            if (stopped != position) {
                throw new IllegalStateException("recording stop " + stopped + ", expected " + position);
            }
            return true;
        });
        int[] seen = {0};
        long[] replayPosition = {0};
        long replayElapsed;
        try (var receiver = archive.replay(recording, 0, position, IPC, REPLAY)) {
            await(() -> receiver.isConnected());
            var assembler = new FragmentAssembler((buffer, offset, length, header) -> {
                if (length != size || buffer.getLong(offset) != seen[0] ||
                    buffer.getByte(offset + length - 1) != 0x55) {
                    throw new IllegalStateException("replay payload mismatch at " + seen[0]);
                }
                seen[0]++;
                replayPosition[0] = header.position();
            });
            long start = System.nanoTime();
            await(() -> {
                receiver.poll(assembler, 100);
                return seen[0] == count;
            });
            replayElapsed = System.nanoTime() - start;
        }
        if (replayPosition[0] != position) throw new IllegalStateException("replay stop");
        archive.purgeRecording(recording);
        if (report) {
            System.out.printf("%d,%d,%d,%d,%d,%d%n", size, count, position, elapsed, replayElapsed, backpressure);
        }
    }

    private static void await(BooleanSupplier condition) {
        long deadline = System.nanoTime() + 120_000_000_000L;
        while (!condition.getAsBoolean()) {
            if (System.nanoTime() >= deadline) throw new IllegalStateException("benchmark timeout");
            Thread.onSpinWait();
        }
    }
}
