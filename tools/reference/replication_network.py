#!/usr/bin/env python3
"""Verify stopped, bounded and resumed replication between two isolated Linux network namespaces."""

import argparse
from contextlib import ExitStack
from pathlib import Path
import subprocess
import tempfile
import uuid

from recording_interop import process
from replication_interop import ready, stop


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("jdk", "jar", "native"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--image", required=True, help="Linux image with Java 25 on PATH")
    parser.add_argument("--platform", required=True, help="Platform matching the native binary")
    args = parser.parse_args()
    fixtures = Path(__file__).resolve().parent
    network = f"aerolith-m8-{uuid.uuid4().hex[:12]}"
    source, destination = (f"{network}-{name}" for name in ("source", "destination"))
    control = "aeron:udp?endpoint=source:39000"
    response = "aeron:udp?endpoint=destination:39001"
    replay = "aeron:udp?endpoint=destination:39002"
    java = ["java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED", "-cp", "/fixture:/aeron.jar"]

    def docker(*command, **kwargs):
        return subprocess.run(["docker", *command], check=True, timeout=30, **kwargs)

    def container(name, alias):
        return ["docker", "run", "--rm", "-i", "--name", name, "--network", network,
                "--network-alias", alias, "--platform", args.platform,
                "-v", f"{args.jar.resolve()}:/aeron.jar:ro",
                "-v", f"{classes}:/fixture:ro"]

    def remove(kind, name):
        subprocess.run(["docker", kind, "rm", *(["-f"] if kind == "container" else []), name],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=15)

    with tempfile.TemporaryDirectory(prefix="aerolith-network-") as classes, ExitStack() as cleanup:
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", classes,
                        fixtures / "StorageHandoff.java", fixtures / "ReplicationInterop.java"],
                       check=True, timeout=25)
        docker("network", "create", network)
        cleanup.callback(remove, "network", network)
        cleanup.callback(remove, "container", source)
        cleanup.callback(remove, "container", destination)
        with process(container(source, "source") + [args.image, *java,
                     "-Daerolith.fixture.control.stream=11",
                     f"-Daerolith.fixture.control.remote={control}", "StorageHandoff",
                     "history-record-and-hold", "/archive", "/driver", "0", "1048576"],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as upstream:
            ready(upstream)
            # CnC 0.2.0 publishes 512 as its little-endian version word once ready.
            start = (
                'java --add-exports=java.base/jdk.internal.misc=ALL-UNNAMED -Daeron.dir=/driver '
                '-cp /aeron.jar io.aeron.driver.MediaDriver >/tmp/driver.log 2>&1 & '
                'pid=$!; trap \'status=$?; kill "$pid" 2>/dev/null || true; wait "$pid" || true; exit "$status"\' EXIT; '
                'until [ "$(od -An -tu4 -N4 /driver/cnc.dat 2>/dev/null | tr -d " ")" = 512 ]; '
                'do kill -0 "$pid" || { cat /tmp/driver.log; exit 1; }; '
                'sleep 0.05; done; /native /driver /archive'
            )
            command = container(destination, "destination") + [
                "-v", f"{args.native.resolve()}:/native:ro", args.image, "sh", "-ec", start]
            with process(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as target:
                ready(target)
                docker("exec", destination, *java, "ReplicationInterop", "/driver", replay,
                       "remote", control, response)
                stop(target)
            stop(upstream)
    print("Stopped, bounded and resumed replication passed across separate Linux driver and network namespaces.")


if __name__ == "__main__":
    main()
