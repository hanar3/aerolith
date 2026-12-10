#!/usr/bin/env python3
"""Matched Java/Rust IPC throughput trials against pinned Aeron."""

import argparse
import csv
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from driver_probe import wait_ready
from recording_interop import process
from replication_interop import ready, stop


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("jdk", "jar", "native", "scratch"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--repetitions", type=int, default=3)
    parser.add_argument("--messages", type=int, default=1024)
    parser.add_argument("--sizes", type=int, nargs="+", default=[32, 64, 256, 1024, 4096, 65536])
    args = parser.parse_args()
    if args.repetitions < 1 or args.messages < 1 or any(not 9 <= n <= 65536 for n in args.sizes):
        parser.error("use positive repetitions and messages and payloads between 9 and 65536 bytes")

    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("trial", "archive", "sync", "payload_bytes", "messages", "logical_bytes",
                     "record_ns", "replay_ns", "backpressure_offers"))
    with tempfile.TemporaryDirectory(prefix="archive-bench-", dir=args.scratch) as temporary:
        root = Path(temporary)
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", root,
                        Path(__file__).with_name("ArchiveThroughput.java")], check=True)
        java = [args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                "-cp", os.pathsep.join((str(root), str(args.jar)))]
        for trial in range(args.repetitions):
            order = ("java", "rust") if trial % 2 == 0 else ("rust", "java")
            for sync in (0, 1):
                for implementation in order:
                    # Fresh process, driver mappings and archive directory for each arm.
                    with tempfile.TemporaryDirectory(dir=root) as case:
                        directory = Path(case)
                        driver = directory / "driver"
                        archive = directory / "archive"
                        driver_cmd = java + [f"-Daeron.dir={driver}", "-Daeron.threading.mode=SHARED",
                                             "io.aeron.driver.MediaDriver"]
                        env = dict(os.environ, AEROLITH_SEGMENT_LENGTH=str(1024 * 1024),
                                   AEROLITH_SYNC=("none", "data")[sync])
                        command = (java + ["ArchiveThroughput", "serve", driver, archive, str(sync)]
                                   if implementation == "java" else [args.native, driver, archive])
                        with process(driver_cmd, stdout=sys.stderr) as running_driver:
                            if not wait_ready(running_driver, driver / "cnc.dat"):
                                raise RuntimeError("Media Driver did not start")
                            with process(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                         text=True, env=env) as server:
                                ready(server)
                                result = subprocess.check_output(
                                    java + ["ArchiveThroughput", "run", driver, str(args.messages),
                                            *map(str, args.sizes)], text=True, timeout=600)
                                stop(server)
                        rows = list(csv.reader(result.splitlines()))
                        if len(rows) != len(args.sizes) or any(len(row) != 6 for row in rows):
                            raise RuntimeError("unexpected throughput output")
                        for row in rows:
                            output.writerow((trial + 1, implementation, sync, *row))
                        sys.stdout.flush()


if __name__ == "__main__":
    main()
