import io.aeron.Aeron;
import io.aeron.ChannelUriStringBuilder;
import io.aeron.archive.Archive;
import io.aeron.archive.ArchiveThreadingMode;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.codecs.SourceLocation;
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
        int errorBufferLength = Integer.parseInt(args[4]);
        try (var driver = MediaDriver.launch(new MediaDriver.Context()
                 .aeronDirectoryName(args[2]).threadingMode(ThreadingMode.SHARED));
             var archive = Archive.launch(new Archive.Context()
                 .aeronDirectoryName(driver.aeronDirectoryName())
                 .archiveDir(directory)
                 .controlChannelEnabled(false)
                 .archiveClientContext(new AeronArchive.Context()
                     .controlResponseChannel("aeron:udp?endpoint=127.0.0.1:0"))
                 .localControlChannel("aeron:ipc")
                 .localControlStreamId(10)
                 .replicationChannel("aeron:udp?endpoint=127.0.0.1:0")
                 .threadingMode(ArchiveThreadingMode.SHARED)
                 .segmentFileLength(65536)
                 .authenticatorSupplier(useChallenge ? ReferenceAuthenticator::new : DefaultAuthenticatorSupplier.INSTANCE)
                 .errorBufferLength(errorBufferLength));
             var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(driver.aeronDirectoryName()));
             var client = AeronArchive.connect(new AeronArchive.Context()
                 .aeron(aeron)
                 .controlRequestChannel("aeron:ipc")
                 .controlRequestStreamId(10)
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
