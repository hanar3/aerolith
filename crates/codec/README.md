# aerolith-codec

Checked SBE message codecs and recording frame layouts for Aeron Archive
1.54.3. The crate includes the pinned Archive and mark schemas and their
upstream license. It has no runtime dependencies and requires no Media Driver.

```rust
use aerolith_codec::{Header, ARCHIVE_SCHEMA_ID, template};

let header = Header::read(&[32, 0, 1, 0, 101, 0, 14, 0])?;
assert_eq!(header.schema_id, ARCHIVE_SCHEMA_ID);
assert_eq!(template(header.schema_id, header.template_id).unwrap().name, "ControlResponse");
# Ok::<(), aerolith_codec::CodecError>(())
```

Rust 1.92 is the minimum supported Rust version. See the
[release policy](https://github.com/hanar3/aerolith/blob/main/docs/release-policy.md)
for the codec API and versioning policy.

Licensed under Apache-2.0. See the packaged LICENSE, NOTICE and schema/LICENSE files.
