# Integrate a trading simulator

Run Aerolith as a separate process beside the Aeron Media Driver. Publish
the simulator's input events to Aeron and let Aerolith record that stream.
To replay a run, feed the Archive replay subscription into the same simulator
event handler. The simulator keeps control of its clock, strategy and fill
models. Aerolith supplies the recorded event stream.

## Runnable example

Start the pinned driver and Aerolith as described in the
[quickstart](../README.md#run-with-pinned-aeron). Set `DRIVER_DIR` to the
driver directory and `AERON_JAR` to the pinned Aeron JAR.

```sh
classes=$(mktemp -d)
"$JAVA_HOME/bin/javac" -cp "$AERON_JAR" -d "$classes" tools/reference/TradingSimExample.java
"$JAVA_HOME/bin/java" --add-exports=java.base/jdk.internal.misc=ALL-UNNAMED \
  -cp "$classes:$AERON_JAR" TradingSimExample "$DRIVER_DIR"
```

The example records three synthetic ticks on IPC stream 4100 and replays them
on stream 4101. It verifies the sequence, price and final position. The run
prints sequences 0–2 and a stop position of 192.

## Adapt it to an existing simulator

- **If it already uses Aeron**, record its existing input channel and stream.
  Point the Archive client at the same local driver directory and Aerolith's
  IPC control stream 10. Use the recorded channel's correct source location.
- **If it consumes files or an in-process queue**, put an Aeron publisher at
  the input boundary. Keep the existing event codec, or define a versioned
  envelope with event type, sequence and simulation timestamp. Start
  recording and confirm the recording counter before publishing the first
  event. On backpressure, retry the same event or fail the run explicitly.
- **Finish capture** by waiting for the recording counter to reach the final
  offered position. Stop recording and confirm the catalog stop. Save the
  recording ID, start and stop positions, event schema version, simulator
  configuration and seed in the simulation run manifest.
- **Replay** into a different stream and assemble fragments before decoding.
  Drive the simulator clock from recorded timestamps. For deterministic
  ordering across several inputs, capture one sequenced stream or define a
  merge order. Compare replayed decisions and fills with the original run.
