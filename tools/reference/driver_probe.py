#!/usr/bin/env python3
"""Run the candidate probe against each pinned reference driver in isolation."""

import argparse
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time


def wait_ready(driver, path):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and driver.poll() is None:
        try:
            with path.open("rb") as file:
                version = file.read(4)
                if len(version) == 4 and any(version):
                    return True
        except FileNotFoundError:
            pass
        time.sleep(0.005)
    return False


def probe(binary, driver_command, driver_name, channel):
    with tempfile.TemporaryDirectory(prefix="aerolith-m1-") as work:
        directory = str(Path(work) / "driver")
        command = [arg.replace("{dir}", directory) for arg in driver_command]
        environment = dict(os.environ, AERON_DIR=directory)
        with tempfile.TemporaryFile() as log:
            driver = subprocess.Popen(command, env=environment, stdout=log, stderr=log)
            try:
                print(f"{driver_name}: {channel}", flush=True)
                if not wait_ready(driver, Path(directory) / "cnc.dat"):
                    print("Driver did not publish a ready CnC file.", flush=True)
                    return False
                result = subprocess.run([binary, directory, channel], timeout=18)
            except subprocess.TimeoutExpired:
                return False
            finally:
                if driver.poll() is None:
                    driver.terminate()
                    try:
                        driver.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        driver.kill()
                        driver.wait()
                log.seek(0)
                output = log.read()
                if output:
                    print(output.decode(errors="replace"), end="")
        return result.returncode == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True)
    parser.add_argument("--aeronmd", required=True)
    parser.add_argument("--java", default="java")
    parser.add_argument("--jar", required=True)
    args = parser.parse_args()
    drivers = [
        ("Java", [args.java, "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                  "-Daeron.dir={dir}", "-cp", args.jar, "io.aeron.driver.MediaDriver"]),
        ("C", [args.aeronmd]),
    ]
    results = []
    for name, command in drivers:
        results.append(probe(args.probe, command, name, "aeron:ipc"))
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        results.append(probe(args.probe, command, name,
                             f"aeron:udp?endpoint=127.0.0.1:{port}"))
    return 0 if all(results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
