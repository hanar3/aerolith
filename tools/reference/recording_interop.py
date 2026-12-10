#!/usr/bin/env python3
"""Run an unmodified Java Archive client against the experimental Rust recorder."""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import select
import socket
import subprocess
import tempfile

from driver_probe import wait_ready


@contextmanager
def process(command, **kwargs):
    child = subprocess.Popen(command, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ["jdk", "jar", "aeronmd", "recorder", "reader"]:
        parser.add_argument(f"--{argument}", type=Path, required=True)
    parser.add_argument("--replay", action="store_true")
    parser.add_argument("--control", action="store_true")
    parser.add_argument("--c-client", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="aerolith-recording-") as directory:
        root = Path(directory)
        classpath = os.pathsep.join((str(root), str(args.jar)))
        java = [args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED"]
        sources = [Path(__file__).with_name("RecordingInterop.java")]
        if args.replay:
            sources.append(Path(__file__).with_name("ReplayInterop.java"))
        if args.control:
            sources.extend(Path(__file__).with_name(name) for name in ("ControlInterop.java", "ControlSecurityInterop.java", "StorageHandoff.java"))
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", root, *sources],
                       check=True, timeout=25)
        for name in ["Java", "C"]:
            driver_dir = root / (name + "-driver")
            archive_dir = root / (name + "-archive")
            driver_command = java + [f"-Daeron.dir={driver_dir}", "-cp", args.jar,
                                     "io.aeron.driver.MediaDriver"] if name == "Java" else [args.aeronmd]
            env = dict(os.environ, AERON_DIR=str(driver_dir))
            with process(driver_command, env=env) as driver:
                if not wait_ready(driver, driver_dir / "cnc.dat"):
                    raise RuntimeError(f"{name} driver failed to start")
                with process([args.recorder, driver_dir, archive_dir], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, text=True) as server:
                    ready, _, _ = select.select([server.stdout], [], [], 10)
                    if not ready or server.stdout.readline().strip() != "READY":
                        raise RuntimeError("Rust recording service failed to start")
                    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as first, \
                         socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as second:
                        first.bind(("127.0.0.1", 0))
                        second.bind(("127.0.0.1", 0))
                        ports = [str(sock.getsockname()[1]) for sock in (first, second)]
                    subprocess.run(java + ["-cp", classpath, "RecordingInterop", driver_dir, *ports],
                                   check=True, timeout=30)
                    if args.control:
                        subprocess.run(java + ["-cp", classpath, "ControlInterop", driver_dir],
                                       check=True, timeout=30)
                        subprocess.run([args.recorder, "--client-check", driver_dir], check=True, timeout=20)
                    if args.c_client:
                        subprocess.run([args.c_client, driver_dir], check=True, timeout=20)
                    if args.replay:
                        subprocess.run(java + ["-cp", classpath, "ReplayInterop", driver_dir, ports[0]],
                                       check=True, timeout=45)
                    server.communicate(input="\n", timeout=10)
                    if server.returncode != 0:
                        raise RuntimeError("Rust recording service did not shut down cleanly")
                if args.control:
                    with process([args.recorder, driver_dir, root / f"{name}-restricted-archive",
                                  "aeron:ipc", "--interop-security"],
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as restricted:
                        ready, _, _ = select.select([restricted.stdout], [], [], 10)
                        if not ready or restricted.stdout.readline().strip() != "READY":
                            raise RuntimeError("Rust security fixture failed to start")
                        subprocess.run(java + ["-cp", classpath, "ControlSecurityInterop", driver_dir],
                                       check=True, timeout=20)
                        restricted.communicate(input="\n", timeout=10)
                        if restricted.returncode != 0:
                            raise RuntimeError("Rust security fixture failed to stop")
            for recording in range(4):
                subprocess.run([args.reader, "read", archive_dir, str(recording), "java"],
                               check=True, timeout=10)
            first_segment = (archive_dir / "4-0.rec").read_bytes()
            next_segment = (archive_dir / "4-65536.rec").read_bytes()
            if (len(first_segment) != 65536 or len(next_segment) != 65536
                    or any(first_segment[:65472])
                    or first_segment[65504:65508] != b"java"
                    or next_segment[32:36] != b"java"):
                raise RuntimeError(f"{name} driver rollover produced incorrect segment bytes")
            print(f"{name} driver: IPC, UDP, spy, multi-image capture, rollover and auto-stop passed.",
                  flush=True)
            if args.replay:
                print(f"{name} driver: finite, bounded and live replay, cancellation and slow-consumer resume passed.",
                      flush=True)

            if args.control:
                print(f"{name} driver: Java listing and response-mode replay, Rust client round trip passed.",
                      flush=True)
            if args.c_client:
                print(f"{name} driver: C Archive client descriptor and position passed.", flush=True)
        if args.control:
            command = java + ["-cp", classpath, "StorageHandoff", "record-and-hold",
                              root / "java-reference-archive", root / "java-reference-driver", "0", "1048576"]
            with process(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as reference:
                ready, _, _ = select.select([reference.stdout], [], [], 15)
                if not ready or reference.stdout.readline().strip() != "READY":
                    raise RuntimeError("Java reference archive failed to start")
                subprocess.run([args.recorder, "--client-check", root / "java-reference-driver", "--expect-challenge"],
                               check=True, timeout=20)
                reference.communicate(input="\n", timeout=10)
                if reference.returncode != 0:
                    raise RuntimeError("Java reference archive failed to stop")
            print("Java Archive: Rust client connect, list and finite replay passed.", flush=True)


if __name__ == "__main__":
    main()
