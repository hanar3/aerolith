# Aerolith engineering guide

Aerolith targets native Rust Aeron Archive interoperability for production use. M0 architecture is approved. M3 recording passes with an experimental native adapter. Native replay and production transport qualification remain open. See the roadmap for milestone gates. Push the verified work to the project repository after each milestone. Releases and crate publication require explicit approval.

- Before changing behavior, read [upstream analysis](docs/upstream-analysis.md) for the pinned source and [compatibility](docs/compatibility.md) for the relevant contract. Preserve frame positions, observable error semantics, and the upstream disk format. Keep Aeron C bindings out of the archive runtime.
- Before changing interfaces or ownership, read [architecture](docs/architecture.md) and the [decision records](docs/adr/README.md). Keep the transport replaceable from the first implementation. Keep backend types inside adapters. Prefer bounded resources, explicit ownership and shutdown, and clear blocking and backpressure contracts.
- Before introducing unsafe Rust, follow [safety](docs/safety.md). Deny `unsafe_op_in_unsafe_fn` once Rust targets exist.
- For each behavior change, identify the upstream symbols and test cases. Implement a coherent slice, run the relevant tests, review safety and performance, and update [feature parity](docs/feature-parity.md) and [test parity](docs/test-parity.md). Preserve upstream assertions and record deliberate differences.
- Before claiming performance, follow [benchmarking](docs/benchmarking.md) and publish reproducible measurements under equivalent conditions. Linux x86_64 is the first performance reference platform.
- Use [roadmap](docs/roadmap.md) for milestone gates. Record substantive design changes and limits where a future contributor can find them. Verify licensing and attribution before importing any upstream material.
