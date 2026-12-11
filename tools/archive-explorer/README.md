# Aerolith Archive Explorer

Browse a stopped Aerolith archive from a local browser. The
catalog shows stream IDs, channels, sources and byte positions. Select a
recording ID to inspect the first 50 stored frames, including fragment flags
and padding. Payload previews show up to 256 bytes as text or hex.

## Run locally

Use Rust 1.92 or later and Python 3.9 or later on macOS or Linux. From the
repository root, run:

```sh
cargo build --manifest-path tools/archive-explorer/Cargo.toml
python3 tools/archive-explorer/serve.py /path/to/archive
```

Open [http://127.0.0.1:8765/](http://127.0.0.1:8765/). A new path initializes an
empty archive on first access. Pass `--port` to use another loopback port and
press Ctrl-C to stop the server.

Stop the archive service or embedded application before using its directory.
The explorer takes a storage lease for each request. Opening the directory uses
normal storage startup, which updates the mark file and can recover unfinished
recordings. Use a copy if you need to preserve the directory byte for byte.
Use archives with default mark settings. For a checksummed archive, pass
`--checksum crc32` or `--checksum crc32c` to match the original writer. That
algorithm applies to both the catalog and segment data.

## Add entries

Enter a stream ID and paste or type one text payload per line. Blank lines are
skipped. Each submission creates a stopped recording under that stream ID
using Aerolith's embedded recording API. To read the new data from another
application, use the returned recording ID. A batch supports 1–100 payloads of
up to 992 UTF-8 bytes each. Successful saves request data and metadata sync.

Use the form only for archives whose consumers accept new recordings containing
plain UTF-8 payloads.

A storage failure can leave a partial recording. Check the catalog before
retrying a failed or interrupted save. The explorer is intended for local
operator use and binds to loopback.
