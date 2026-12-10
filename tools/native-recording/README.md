# Native Archive adapter

This standalone tool builds the replaceable recording, replay and control adapter for the
pinned Aeron 1.54.3 driver. It depends on `aeron-rs` 0.1.8 through a small
patch applied to the verified crates.io source archive. The workspace
library and its tests remain independent of the driver adapter.

The upstream crate is Apache-2.0, Copyright 2020 UT OVERSEAS INC. Its
package retains the upstream source notices and license when the build
extracts it. The patch applies to upstream source at
[`7a384d2`](https://github.com/UnitedTraders/aeron-rs/tree/7a384d2de50ba040a05756655ab6053c41b54e8b).

Run the build with Python 3.12 or later and Rust 1.92 or later.

```sh
python3 tools/native-recording/build.py /path/to/aeron-rs-0.1.8.crate
```

See [M5 control verification](../../docs/compatibility.md#m5-control-verification)
for the runnable harness, observed behavior and limits. The internal
`--interop-security` option is a fixture with fixed test credentials.
