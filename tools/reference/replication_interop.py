#!/usr/bin/env python3
"""Verify M7 replication and subscription paths against pinned Java Aeron."""

import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import select
import socket
import subprocess
import tempfile

from driver_probe import wait_ready
from recording_interop import process


def ready(child):
    selected, _, _ = select.select([child.stdout], [], [], 15)
    if not selected or child.stdout.readline().strip() != "READY":
        raise RuntimeError("Archive did not become ready")


def stop(child):
    child.communicate(input="\n", timeout=10)
    if child.returncode != 0:
        raise RuntimeError("Archive failed to shut down")


def loopback_channel():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as port:
        port.bind(("127.0.0.1", 0))
        return f"aeron:udp?endpoint=127.0.0.1:{port.getsockname()[1]}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("jdk", "jar", "native"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--c-driver", type=Path, help="Run both Archive directions on this pinned C Media Driver")
    args = parser.parse_args()
    sources = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="aerolith-replication-") as temporary, ExitStack() as drivers:
        root = Path(temporary)
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", root,
                        sources / "StorageHandoff.java", sources / "ReplicationInterop.java"],
                       check=True, timeout=25)
        java = [args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                "-cp", os.pathsep.join((str(root), str(args.jar)))]
        src = root / "source"
        driver_dir = root / "java-source-driver"
        remote_control = loopback_channel()
        if args.c_driver:
            driver = drivers.enter_context(process([args.c_driver], env=dict(os.environ, AERON_DIR=str(driver_dir))))
            if not wait_ready(driver, driver_dir / "cnc.dat"):
                raise RuntimeError("C Media Driver did not become ready")
        external = ["-Daerolith.fixture.external.driver=true"] if args.c_driver else []
        fixture = java + external + ["-Daerolith.fixture.control.stream=11",
                          f"-Daerolith.fixture.control.remote={remote_control}", "StorageHandoff",
                          "history-record-and-hold", src, driver_dir, "0", "1048576"]
        with process(fixture, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as source:
            ready(source)
            with process([args.native, driver_dir, root / "rust-destination"], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, text=True) as destination:
                ready(destination)
                subprocess.run(java + ["ReplicationInterop", driver_dir, loopback_channel(), "rust", loopback_channel().replace("endpoint=", "control="),
                                       loopback_channel(), remote_control, loopback_channel(), loopback_channel(),
                                       loopback_channel(), loopback_channel(), loopback_channel(), args.native], check=True, timeout=85)
                stop(destination)
            stop(source)
        print("Java to Rust: stopped, resumed, concurrent live, bounded, cancelled, tagged, "
              "UDP response-mode and merged replication passed.", flush=True)
        print("Rust subscriber against Java Archive: wildcard replay merge, rejected-block redelivery, "
              "and live loss, catch-up and rejoin passed.", flush=True)

        driver_dir = root / "rust-source-driver"
        command = [args.c_driver] if args.c_driver else java + [f"-Daeron.dir={driver_dir}", "io.aeron.driver.MediaDriver"]
        with process(command, env=dict(os.environ, AERON_DIR=str(driver_dir))) as driver:
            if not wait_ready(driver, driver_dir / "cnc.dat"):
                raise RuntimeError("Media Driver did not become ready")
            with process([args.native, driver_dir, src], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         text=True, env=dict(os.environ, AEROLITH_CONTROL_STREAM="11")) as source:
                ready(source)
                subprocess.run(java + ["ReplicationInterop", driver_dir, loopback_channel(),
                                       "java", root / "java-destination"], check=True, timeout=35)
                stop(source)
        print("Rust Archive to Java Archive: stopped replication passed.", flush=True)


if __name__ == "__main__":
    main()
