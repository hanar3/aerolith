#!/usr/bin/env python3
"""Check compatible directory handoffs with a pinned Java Archive."""

import argparse
import itertools
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time


def run(command):
    subprocess.run(command, check=True, timeout=25)


def await_ready(process):
    ready, _, _ = select.select([process.stdout], [], [], 20)
    if not ready or not process.stdout.readline().startswith("READY"):
        raise RuntimeError("owner did not report readiness")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--jdk", type=Path, required=True)
    parser.add_argument("--archive-tool", type=Path)
    args = parser.parse_args()
    source = Path(__file__).with_name("StorageHandoff.java")
    with tempfile.TemporaryDirectory(prefix="aerolith-storage-") as work:
        root = Path(work)
        classes = root / "classes"
        classes.mkdir()
        run([args.jdk / "bin/javac", "-cp", args.jar, "-d", classes, source])
        launcher = [
            args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
            "-cp", os.pathsep.join((str(args.jar), str(classes))), "StorageHandoff",
        ]
        driver_ids = itertools.count()

        def java(action, archive, recording=0):
            error_buffer = 2 * 1024 * 1024 if archive.name == "mixed" else 1024 * 1024
            return launcher + [action, archive, root / f"driver-{next(driver_ids)}",
                               str(recording), str(error_buffer)]

        mixed = root / "mixed"
        run(java("record", mixed, 0))
        run([args.rust, "read", mixed, "0", "java"])
        run([args.rust, "write", mixed, "1"])
        if (mixed / "archive-mark.dat").stat().st_size < 8192 + 2 * 1024 * 1024:
            raise RuntimeError("Rust truncated the Java mark error buffer")
        run(java("replay", mixed, 1))
        run(java("record", mixed, 2))
        run([args.rust, "read", mixed, "2", "java"])
        print("Java → Rust → Java directory handoff and next IDs verified.", flush=True)

        native = root / "native"
        run([args.rust, "write", native, "0"])
        run(java("replay", native, 0))
        print("Java replayed the Rust-created archive with exact payload, position, and reserved value.", flush=True)

        with subprocess.Popen(java("hold", native), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as holder:
            try:
                await_ready(holder)
                loser = subprocess.run([args.rust, "write", native, "1"], capture_output=True, text=True, timeout=10)
                if loser.returncode == 0 or "DirectoryBusy" not in loser.stderr:
                    raise RuntimeError(f"Rust accepted a Java-owned directory: {loser.stderr}")
            finally:
                try:
                    holder.communicate(input="\n", timeout=10)
                except subprocess.TimeoutExpired:
                    holder.kill()
                    holder.communicate()
                    raise
            if holder.returncode != 0:
                raise RuntimeError("Java owner failed")
        print("Rust rejected the active Java mark.", flush=True)

        crash = root / "crash"
        with subprocess.Popen([args.rust, "hold", crash, "0"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as holder:
            try:
                await_ready(holder)
                loser = subprocess.run(java("hold", crash), input="\n", capture_output=True, text=True, timeout=20)
                if loser.returncode == 0 or "active" not in loser.stderr.lower():
                    raise RuntimeError(f"Java accepted a Rust-owned directory: {loser.stderr}")
            finally:
                holder.kill()
                holder.wait(timeout=10)
        recover = [args.archive_tool, "recover", crash] if args.archive_tool else [args.rust, "read", crash, "0", "rust"]
        deadline = time.monotonic() + 12
        while True:
            reopened = subprocess.run(recover, capture_output=True, text=True, timeout=10)
            if reopened.returncode == 0:
                break
            if "DirectoryBusy" not in reopened.stderr or time.monotonic() >= deadline:
                raise RuntimeError(f"Rust process-kill recovery failed: {reopened.stderr}")
            time.sleep(0.05)
        if args.archive_tool:
            verified = subprocess.check_output([args.archive_tool, "verify", crash, "0"], text=True, timeout=10)
            if verified.strip() != "1 frames through position 64":
                raise RuntimeError(f"offline recovery produced unexpected verification: {verified}")
        run(java("replay", crash, 0))
        print("Java rejected the active Rust mark. Rust recovered the recording after process kill.", flush=True)


if __name__ == "__main__":
    main()
