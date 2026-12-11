#!/usr/bin/env python3
"""Build the isolated native recording and replay adapter from pinned Apache-2.0 source."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crate", type=Path, help="crates.io aeron-rs 0.1.8 package")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--release", action="store_true")
    args = parser.parse_args()
    crate = args.crate.resolve()
    expected = "a93cb320ebba0d7eab67be641a842e460209b66ab2f8751a2f090f39a09ddc78"
    if hashlib.sha256(crate.read_bytes()).hexdigest() != expected:
        raise SystemExit("aeron-rs crate SHA-256 does not match the pinned release")
    tool = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="aerolith-native-src-") as work:
        with tarfile.open(crate) as package:
            package.extractall(work, filter="data")
        source = Path(work) / "aeron-rs-0.1.8"
        patch = tool / "aeron-rs-0.1.8.patch"
        subprocess.run(["patch", "-p1", "-i", patch], cwd=source, check=True)
        command = ["cargo", "build", "--locked", "--manifest-path", tool / "Cargo.toml",
                   "--config", f"patch.crates-io.aeron-rs.path={json.dumps(str(source))}"]
        if args.release:
            command.append("--release")
        command.extend(["--bin", "aerolith-native-recording", "--example", "aeron_application"])
        if args.offline:
            command.append("--offline")
        subprocess.run(command, check=True)


if __name__ == "__main__":
    main()
