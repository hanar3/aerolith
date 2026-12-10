# 002 Archive duty cycles and resource ownership

**Status** Accepted

**Problem.** Busy control, slow disk, replay backpressure and too many sessions must have bounded effects. Java concentrates control in `ArchiveConductor` and moves recorder and replayer work to dedicated agents in dedicated mode.

**Decision.** Use explicit owner-local state machines with bounded work and queues. Drive the same session logic from one caller, one shared thread, or dedicated workers. Give lifecycle operations an explicit completion and keep shared atomics limited to documented published positions and lifecycle facts.

**Alternatives and cost.** A general async runtime gives timers and I/O scheduling but adds an executor contract and still requires file and driver ownership. A per-session thread simplifies blocking logic and consumes more resources at concurrency. A fixed set of polling owners requires budgeting and attention to idle CPU and slow I/O effects.

**Gate.** Use deterministic state-machine schedules and model bounded handoffs with Loom. Exercise control latency under a slow writer or replay consumer. Profile polling CPU, queue wait and tail latency in each mode with matching workloads. Confirm cleanup at each startup and shutdown failure.
