#!/usr/bin/env python3
"""Verify the completed M6 storage operations with the pinned Java Archive."""

import argparse
import os
from pathlib import Path
import select
import shutil
import struct
import subprocess
import tempfile

from driver_probe import wait_ready
from recording_interop import process


def build_legacy(source, legacy):
    """Reframe a real stopped Java recording as an Aeron 2.1 fixed entry."""
    legacy.mkdir()
    header_length = 32
    slot_length = 1024
    v2 = (2 << 16) | (1 << 8)
    catalog = (source / "archive.catalog").read_bytes()
    (body_length,) = struct.unpack_from("<i", catalog, header_length)
    first = bytearray(catalog[header_length:header_length + 32 + body_length])
    offset = 32 + 80
    for _ in range(3):
        (length,) = struct.unpack_from("<I", first, offset)
        offset += 4 + length
    first = first[:offset]
    struct.pack_into("<i", first, 0, len(first) - 32)
    output = bytearray(2 * slot_length)
    struct.pack_into("<ii", output, 0, v2, slot_length)
    output[slot_length:slot_length + len(first)] = first
    (legacy / "archive.catalog").write_bytes(output)
    mark = bytearray(8192 + 1024 * 1024)
    struct.pack_into("<i", mark, 0, v2)
    struct.pack_into("<ii", mark, 44, 8192, 1024 * 1024)
    (legacy / "archive-mark.dat").write_bytes(mark)
    for name in source.glob("*.rec"):
        shutil.copyfile(name, legacy / name.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("jdk", "jar", "native", "tool"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    args = parser.parse_args()
    src = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="aerolith-storage-completion-") as temporary:
        root = Path(temporary)
        subprocess.run([args.jdk / "bin/javac", "-cp", args.jar, "-d", root,
                        src / "StorageHandoff.java", src / "M6CompletionInterop.java"],
                       check=True, timeout=25)
        java = [args.jdk / "bin/java", "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                "--add-opens=java.base/java.util.zip=ALL-UNNAMED", "-cp", os.pathsep.join((str(root), str(args.jar)))]
        driver_number = 0

        def handoff(action, directory, *, id_=0, checksum=None):
            nonlocal driver_number
            driver_number += 1
            properties = [] if checksum is None else [
                f"-Daeron.archive.record.checksum={checksum}",
                f"-Daeron.archive.replay.checksum={checksum}"]
            subprocess.run(java + properties + ["StorageHandoff", action, directory,
                root / f"java-driver-{driver_number}", str(id_), "1048576"], check=True, timeout=30)

        def rust_service(directory, scenario, mode):
            nonlocal driver_number
            driver_number += 1
            driver_dir = root / f"rust-driver-{driver_number}"
            with process(java + [f"-Daeron.dir={driver_dir}", "io.aeron.driver.MediaDriver"]) as driver:
                if not wait_ready(driver, driver_dir / "cnc.dat"):
                    raise RuntimeError("Media Driver failed to start")
                with process([args.native, driver_dir, directory], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, text=True,
                             env=dict(os.environ, AEROLITH_CHECKSUM=mode)) as server:
                    ready, _, _ = select.select([server.stdout], [], [], 10)
                    if not ready or server.stdout.readline().strip() != "READY":
                        raise RuntimeError("Rust Archive failed to start")
                    subprocess.run(java + ["M6CompletionInterop", driver_dir, scenario],
                                   check=True, timeout=25)
                    server.communicate(input="\n", timeout=10)
                    if server.returncode != 0:
                        raise RuntimeError("Rust Archive failed to stop")

        for name, mode in [("CRC-32", "crc32"), ("CRC-32C", "crc32c")]:
            checksummed = root / mode
            handoff("history-record", checksummed, checksum=name)
            subprocess.run([args.tool, "--checksum", mode, "verify", checksummed, "0"],
                           check=True, timeout=10)
            rust_service(checksummed, "extend", mode)
            handoff("history-replay-extended", checksummed, checksum=name)
            with (checksummed / "0-65536.rec").open("r+b") as segment:
                segment.seek(160)
                segment.write(b"X")
            corrupt = subprocess.run([args.tool, "--checksum", mode, "verify", checksummed, "0"],
                                     capture_output=True, text=True, timeout=10)
            if corrupt.returncode == 0 or "checksum mismatch" not in corrupt.stderr:
                raise RuntimeError("verification did not report the damaged checked frame")
            subprocess.run([args.tool, "--checksum", mode, "repair-tail", checksummed, "0", "65664"],
                           check=True, timeout=10)
            handoff("history-replay-original", checksummed, checksum=name)
            print(f"{name}: Java recording, Rust extension, channel update and repair, Java replay passed.",
                  flush=True)

        migrated = root / "migrated"
        rust_service(migrated, "migrate", "crc32c")
        handoff("history-replay-migrated", migrated, id_=1, checksum="CRC-32C")
        handoff("history-java-extend-migrated", migrated, id_=1, checksum="CRC-32C")
        verification = subprocess.check_output(
            [args.tool, "--checksum", "crc32c", "verify", migrated, "1"], text=True, timeout=10)
        if verification.strip() != "3 frames through position 65664":
            raise RuntimeError(f"Java extension verification failed: {verification}")
        print("Cross-recording migration, Java replay and Java extension passed.", flush=True)

        modern = root / "modern"
        legacy = root / "legacy"
        upgraded = root / "upgraded"
        handoff("history-record", modern)
        build_legacy(modern, legacy)
        before = (legacy / "archive.catalog").read_bytes()
        subprocess.run([args.tool, "upgrade-v2", legacy, upgraded], check=True, timeout=20)
        if (legacy / "archive.catalog").read_bytes() != before:
            raise RuntimeError("legacy catalog was modified")
        handoff("history-replay-original", upgraded)
        print("Major-2 catalog conversion and Java directory replay passed.", flush=True)


if __name__ == "__main__":
    main()
