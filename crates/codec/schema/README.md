# Aeron Archive schemas

These unmodified XML files come from
[Aeron 1.54.3](https://github.com/aeron-io/aeron/tree/eb673942a2e9f8e24978be56c38357b41f2c250f/aeron-archive/src/main/resources/archive).
The accompanying Apache 2.0 license is from the pinned Aeron repository.
Run `python3 tools/generate_schema.py` from the repository root to regenerate
the Rust layouts. The generator also accepts `--check` to compare against the
checked-in output. Java and C reference codecs use SBE 1.42.1.
