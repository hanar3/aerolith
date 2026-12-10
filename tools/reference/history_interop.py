#!/usr/bin/env python3
"""Exercise Rust and Java history edits on a shared Aeron-format directory."""

import argparse
import os
from pathlib import Path
import select
import subprocess
import tempfile

from driver_probe import wait_ready
from recording_interop import process


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("jdk", "jar", "native", "storage", "tool"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    args = parser.parse_args()
    sources = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="aerolith-history-") as temporary:
        root = Path(temporary)
        archive = root / "archive"
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", root,
                        sources / "StorageHandoff.java", sources / "HistoryInterop.java"],
                       check=True, timeout=20)
        java = [args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                "-cp", os.pathsep.join((str(root), str(args.jar)))]

        def handoff(action):
            subprocess.run(java + ["StorageHandoff", action, archive, root / ("driver-" + action),
                                   "0", "1048576"], check=True, timeout=25)

        def edit(operation, *fields):
            return subprocess.check_output([args.storage, "history-edit", archive, operation, "0", *fields],
                                           text=True, timeout=10).strip()

        def verify(expected):
            actual = subprocess.check_output([args.tool, "verify", archive, "0"], text=True, timeout=10).strip()
            if actual != expected:
                raise RuntimeError(f"verification returned {actual!r}, expected {expected!r}")

        handoff("history-record")
        handoff("history-detach")
        verify("2 frames through position 65664")
        if edit("attach") != "1":
            raise RuntimeError("Rust did not restore the Java-detached segment")
        verify("3 frames through position 65664")

        driver_dir = root / "rust-archive-driver"
        with process(java + [f"-Daeron.dir={driver_dir}", "io.aeron.driver.MediaDriver"]) as driver:
            if not wait_ready(driver, driver_dir / "cnc.dat"):
                raise RuntimeError("Media Driver failed to start")
            with process([args.native, driver_dir, archive], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, text=True) as native:
                ready, _, _ = select.select([native.stdout], [], [], 10)
                if not ready or native.stdout.readline().strip() != "READY":
                    raise RuntimeError("Rust archive failed to start")
                subprocess.run(java + ["HistoryInterop", driver_dir], check=True, timeout=20)
                native.communicate(input="\n", timeout=10)
                if native.returncode != 0:
                    raise RuntimeError("Rust archive failed to shut down")

        edit("detach", "65536")
        handoff("history-attach-and-replay")
        handoff("history-delete-prefix")
        verify("1 frames through position 65600")
        if edit("purge") != "1" or list(archive.glob("0-*.rec")):
            raise RuntimeError("Rust failed to purge the recording")
        handoff("history-absent")
        print("Java and Rust handoff passed after detach, attach, truncate, prefix delete and purge.")


if __name__ == "__main__":
    main()
