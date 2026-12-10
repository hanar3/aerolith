import io.aeron.Aeron;
import io.aeron.archive.client.AeronArchive;
import io.aeron.archive.client.ArchiveException;
import io.aeron.archive.codecs.SourceLocation;
import io.aeron.security.CredentialsSupplier;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

class ControlSecurityInterop {
    static final byte[] CHALLENGE = "m5-challenge".getBytes(StandardCharsets.US_ASCII);
    static final byte[] ANSWER = "m5-answer".getBytes(StandardCharsets.US_ASCII);

    static CredentialsSupplier credentials(boolean valid) {
        return new CredentialsSupplier() {
            public byte[] encodedCredentials() { return new byte[0]; }

            public byte[] onChallenge(byte[] challenge) {
                if (!Arrays.equals(challenge, CHALLENGE)) throw new IllegalStateException("unexpected challenge");
                return valid ? ANSWER : new byte[0];
            }
        };
    }

    private static AeronArchive connect(Aeron aeron, boolean valid) {
        return AeronArchive.connect(new AeronArchive.Context().aeron(aeron)
            .controlRequestChannel("aeron:ipc").controlRequestStreamId(10)
            .controlResponseChannel("aeron:ipc").credentialsSupplier(credentials(valid))
            .messageTimeoutNs(5_000_000_000L));
    }

    public static void main(String[] args) {
        try (var aeron = Aeron.connect(new Aeron.Context().aeronDirectoryName(args[0]))) {
            try (var archive = connect(aeron, true)) {
                if (archive.archiveId() < 0) throw new IllegalStateException("missing archive identifier");
                try {
                    archive.startRecording("aeron:ipc", 200, SourceLocation.LOCAL, false);
                    throw new IllegalStateException("recording request was authorized");
                } catch (ArchiveException failure) {
                    if (failure.errorCode() != ArchiveException.UNAUTHORISED_ACTION) throw failure;
                }
            }
            try (var ignored = connect(aeron, false)) {
                throw new IllegalStateException("bad credentials were accepted");
            } catch (ArchiveException failure) {
                if (failure.errorCode() != ArchiveException.AUTHENTICATION_REJECTED) throw failure;
            }
        }
    }
}
