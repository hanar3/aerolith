import io.aeron.Aeron;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.archive.Archive;
import io.aeron.archive.ArchiveThreadingMode;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.codecs.SourceLocation;
import java.nio.file.Files;
import io.aeron.archive.status.RecordingPos;
import io.aeron.driver.MediaDriver;
import io.aeron.driver.ThreadingMode;
import io.aeron.security.Authenticator;
import io.aeron.security.CredentialsSupplier;
import io.aeron.security.DefaultAuthenticatorSupplier;
import io.aeron.security.SessionProxy;
import java.io.File;
import java.util.Arrays;
import java.util.function.BooleanSupplier;
import org.agrona.concurrent.UnsafeBuffer;

class StorageHandoff {
    private static final int STREAM = 44;
    private static final String CHANNEL = new ChannelUriStringBuilder()
        .media("ipc").termLength(65536).mtu(1024).build();
    private static final byte[] JAVA = {'j', 'a', 'v', 'a'};
    private static final byte[] CHALLENGE = {'m', '5', '-', 'c', 'h', 'a', 'l', 'l', 'e', 'n', 'g', 'e'};
    private static final byte[] ANSWER = {'m', '5', '-', 'a', 'n', 's', 'w', 'e', 'r'};
    private static final byte[] RUST = {'r', 'u', 's', 't'};

    public static void main(String[] args) throws Exception {
        String action = args[0];
        boolean useChallenge = action.equals("record-and-hold");
        File directory = new File(args[1]);
        long id = Long.parseLong(args[3]);
        int controlStream = Integer.getInteger("aerolith.fixture.control.stream", 10);
        String remoteControl = System.getProperty("aerolith.fixture.control.remote");
        int errorBufferLength = Integer.parseInt(args[4]);
        try (var driver = Boolean.getBoolean("aerolith.fixture.external.driver") ? null :
                 MediaDriver.launch(new MediaDriver.Context()
                 .aeronDirectoryName(args[2]).threadingMode(ThreadingMode.SHARED));
             var archive = Archive.launch(new Archive.Context()
                 .aeronDirectoryName(args[2])
                 .archiveDir(directory)
                 .controlChannelEnabled(remoteControl != null)
                 .controlChannel(remoteControl == null ? "aeron:udp?endpoint=127.0.0.1:0" : remoteControl)
                 .controlStreamId(controlStream)
                 .archiveClientContext(new AeronArchive.Context()
                     .controlResponseChannel("aeron:udp?endpoint=127.0.0.1:0"))
                 .localControlChannel("aeron:ipc")
                 .localControlStreamId(controlStream)
                 .replicationChannel("aeron:udp?endpoint=127.0.0.1:0")
                 .threadingMode(ArchiveThreadingMode.SHARED)
                 .segmentFileLength(65536)
                 .authenticatorSupplier(useChallenge ? ReferenceAuthenticator::new : DefaultAuthenticatorSupplier.INSTANCE)
                 .errorBufferLength(errorBufferLength));
             var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[2]));
             var client = AeronArchive.connect(new AeronArchive.Context()
                 .aeron(aeron)
                 .controlRequestChannel("aeron:ipc")
                 .controlRequestStreamId(controlStream)
                 .controlResponseChannel("aeron:ipc")
                 .credentialsSupplier(new CredentialsSupplier() {
                     public byte[] encodedCredentials() { return new byte[0]; }
                     public byte[] onChallenge(byte[] bytes) {
                         ensure(Arrays.equals(bytes, CHALLENGE), "unexpected challenge");
                         return ANSWER;
                     }
                 })
                 .messageTimeoutNs(5_000_000_000L))) {
            switch (action) {
                case "record" -> record(aeron, client, id);
                case "replay" -> replay(client, id);
                case "history-replay-original" -> historyReplay(client, id, 65472, 65664);
                case "history-replay-extended" -> historyReplay(client, id, 65472, 65728);
                case "history-replay-migrated" -> historyReplay(client, id, 65472, 65600);
                case "history-java-extend-migrated" -> {
                    historyExtend(aeron, client, id, 65600);
                    historyReplay(client, id, 65472, 65664);
                }
                case "history-record" -> historyRecord(aeron, client);
                case "history-record-and-hold" -> {
                    historyRecord(aeron, client);
                    System.out.println("READY");
                    System.in.read();
                }
                case "history-detach" -> {
                    client.detachSegments(id, 65536);
                    ensure(client.getStartPosition(id) == 65536, "detached start");
                }
                case "history-attach-and-replay" -> {
                    ensure(client.attachSegments(id) == 1, "restored segment");
                    historyReplay(client, id, 65472, 65600);
                }
                case "history-delete-prefix" -> {
                    client.detachSegments(id, 65536);
                    ensure(client.deleteDetachedSegments(id) == 1, "deleted prefix count");
                    await("physical deletion", () -> !Files.exists(directory.toPath().resolve(id + "-0.rec")));
                    historyReplay(client, id, 65536, 65600);
                }
                case "history-absent" -> ensure(client.listRecording(id,
                    (s, c, r, ts, tt, start, stop, term, segment, size, mtu, session, stream, stripped, original, source) ->
                        { throw new IllegalStateException("purged recording is still listed"); }) == 0, "purged descriptor");
                case "record-and-hold" -> {
                    record(aeron, client, id);
                    System.out.println("READY");
                    System.in.read();
                }
                case "hold" -> {
                    System.out.println("READY");
                    System.in.read();
                }
                default -> throw new IllegalArgumentException("unknown action");
            }
        }
    }

    private static class ReferenceAuthenticator implements Authenticator {
        private final java.util.Map<Long, Boolean> accepted = new java.util.HashMap<>();
        public void onConnectRequest(long session, byte[] bytes, long now) {}
        public void onConnectedSession(SessionProxy proxy, long now) { proxy.challenge(CHALLENGE); }
        public void onChallengeResponse(long session, byte[] response, long now) {
            accepted.put(session, Arrays.equals(response, ANSWER));
        }
        public void onChallengedSession(SessionProxy proxy, long now) {
            Boolean accept = accepted.get(proxy.sessionId());
            if (Boolean.TRUE.equals(accept) && proxy.authenticate(new byte[0])) {
                accepted.remove(proxy.sessionId());
            } else if (Boolean.FALSE.equals(accept)) {
                proxy.reject();
                accepted.remove(proxy.sessionId());
            }
        }
    }

    private static void record(Aeron aeron, AeronArchive archive, long expectedId) {
        long subscription = archive.startRecording(CHANNEL, STREAM, SourceLocation.LOCAL);
        try (var publication = aeron.addExclusivePublication(CHANNEL, STREAM)) {
            int[] counter = {-1};
            await("recording counter", () -> {
                counter[0] = RecordingPos.findCounterIdBySession(
                    aeron.countersReader(), publication.sessionId(), archive.archiveId());
                return counter[0] >= 0;
            });
            long id = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
            ensure(id == expectedId, "unexpected recording ID " + id);
            var bytes = new UnsafeBuffer(JAVA);
            await("offer", () -> publication.offer(bytes, 0, bytes.capacity()) > 0);
            await("recording position", () -> archive.getRecordingPosition(id) == 64);
            archive.stopRecording(subscription);
            await("stopped descriptor", () -> archive.getStopPosition(id) == 64);
        }
    }

    private static void historyRecord(Aeron aeron, AeronArchive archive) {
        String channel = new ChannelUriStringBuilder().media("ipc").mtu(1024)
            .initialPosition(65472, 15, 65536).build();
        long subscription = archive.startRecording(channel, STREAM, SourceLocation.LOCAL);
        try (var publication = aeron.addExclusivePublication(channel, STREAM)) {
            int[] counter = {-1};
            await("history counter", () -> {
                counter[0] = RecordingPos.findCounterIdBySession(
                    aeron.countersReader(), publication.sessionId(), archive.archiveId());
                return counter[0] >= 0;
            });
            long recording = RecordingPos.getRecordingId(aeron.countersReader(), counter[0]);
            ensure(recording == 0, "history fixture ID");
            var bytes = new UnsafeBuffer(JAVA);
            for (long end : new long[]{65536, 65600, 65664}) {
                await("history offer", () -> publication.offer(bytes, 0, bytes.capacity(),
                    (buffer, offset, length) -> 777) == end);
            }
            await("history recorded position", () -> archive.getRecordingPosition(recording) == 65664);
            archive.stopRecording(subscription);
            ensure(archive.getStopPosition(recording) == 65664, "history stop");
        }
    }

    private static void historyExtend(Aeron aeron, AeronArchive archive, long id, long start) {
        String channel = new ChannelUriStringBuilder().media("ipc").mtu(1024)
            .initialPosition(start, 15, 65536).build();
        long subscription = archive.extendRecording(id, channel, STREAM, SourceLocation.LOCAL, false);
        try (var publication = aeron.addExclusivePublication(channel, STREAM)) {
            await("Java extension counter", () -> archive.getRecordingPosition(id) == start);
            var bytes = new UnsafeBuffer(JAVA);
            await("Java extension offer", () -> publication.offer(bytes, 0, bytes.capacity(),
                (buffer, offset, length) -> 777) == start + 64);
            await("Java extension recorded", () -> archive.getRecordingPosition(id) == start + 64);
            archive.stopRecording(subscription);
        }
    }

    private static void historyReplay(AeronArchive archive, long id, long start, long stop) {
        ensure(archive.getStartPosition(id) == start && archive.getStopPosition(id) == stop,
            "history replay bounds");
        try (var subscription = archive.replay(id, -1, AeronArchive.REPLAY_ALL_AND_STOP, "aeron:ipc", STREAM + 1)) {
            long[] position = {start};
            await("history replay", () -> {
                subscription.poll((buffer, offset, length, header) -> {
                    var bytes = new byte[length];
                    buffer.getBytes(offset, bytes);
                    position[0] += 64;
                    ensure(header.position() == position[0], "history replay position");
                    ensure(Arrays.equals(bytes, JAVA) && header.reservedValue() == 777, "history replay data");
                }, 8);
                return position[0] == stop;
            });
        }
    }

    private static void replay(AeronArchive archive, long id) {
        ensure(archive.getStopPosition(id) == 64, "Rust descriptor stop position");
        try (var subscription = archive.replay(id, 0, 64, "aeron:ipc", STREAM + 1)) {
            await("replay", () -> subscription.poll((buffer, offset, length, header) -> {
                byte[] bytes = new byte[length];
                buffer.getBytes(offset, bytes);
                ensure(Arrays.equals(bytes, RUST), "replayed bytes");
                ensure(header.reservedValue() == 777, "replayed reserved value");
                ensure(header.position() == 64, "replayed position");
            }, 1) == 1);
        }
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
