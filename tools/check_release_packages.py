#!/usr/bin/env python3
"""Build, inspect, and use both release packages using an offline local registry."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--allow-dirty", action="store_true", help="check changes before committing")
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]

    with tempfile.TemporaryDirectory(prefix="aerolith-release-") as directory:
        work = Path(directory)
        registry = work / "registry"
        index = registry / "index/ae/ro"
        index.mkdir(parents=True)
        target = work / "target"
        env = dict(os.environ, CARGO_HOME=str(work / "cargo-home"))
        config = [
            "--config", 'source.crates-io.replace-with="release-check"',
            "--config", f"source.release-check.local-registry={json.dumps(str(registry))}",
        ]
        for name in ("aerolith-codec", "aerolith-archive"):
            command = ["cargo", "package", "-p", name, "--offline", "--locked",
                       "--target-dir", str(target), *config]
            if args.allow_dirty:
                command.append("--allow-dirty")
            subprocess.run(command, cwd=ROOT, env=env, check=True)

            stem = f"{name}-{version}"
            package = target / "package" / f"{stem}.crate"
            expected = {"LICENSE": "LICENSE", "NOTICE": "NOTICE",
                        "README.md": f"crates/{name.removeprefix('aerolith-')}/README.md"}
            if name == "aerolith-codec":
                for filename in ("LICENSE", "aeron-archive-codecs.xml", "aeron-archive-mark-codecs.xml"):
                    expected[f"schema/{filename}"] = f"crates/codec/schema/{filename}"
            with tarfile.open(package) as archive:
                for filename, source in expected.items():
                    if read_file(archive, f"{stem}/{filename}") != (ROOT / source).read_bytes():
                        raise SystemExit(f"{stem}: mismatched {filename}")
                manifest = tomllib.loads(read_file(archive, f"{stem}/Cargo.toml").decode())
                if manifest["package"]["license"] != "Apache-2.0":
                    raise SystemExit(f"{stem}: unexpected license metadata")
                if name == "aerolith-archive":
                    prefix = f"{stem}/examples/"
                    if any(path.startswith(prefix + "aeron_application/") for path in archive.getnames()):
                        raise SystemExit("repository-only native example leaked into archive package")
                    example = read_file(archive, prefix + "application_integration.rs")

            # Stage exactly the inspected tarball. The archive and consumer
            # resolve it through Cargo's regular registry dependency path.
            contents = package.read_bytes()
            (registry / package.name).write_bytes(contents)
            dependencies = [
                {"name": dependency, "req": fields["version"], "features": [],
                 "optional": False, "default_features": True, "target": None, "kind": "normal"}
                for dependency, fields in manifest.get("dependencies", {}).items()
            ]
            entry = {"name": name, "vers": version, "deps": dependencies,
                     "cksum": hashlib.sha256(contents).hexdigest(), "features": {},
                     "yanked": False, "rust_version": manifest["package"]["rust-version"]}
            (index / name).write_text(json.dumps(entry) + "\n")
            print(f"Verified {stem}: {', '.join(expected)}", flush=True)

        consumer = work / "consumer"
        (consumer / "src").mkdir(parents=True)
        (consumer / "src/main.rs").write_bytes(example)
        (consumer / "Cargo.toml").write_text(
            '[package]\nname = "aerolith-release-smoke"\nversion = "0.0.0"\nedition = "2024"\n'
            f'[dependencies]\naerolith-archive = "={version}"\n'
        )
        subprocess.run(["cargo", "run", "--offline", *config, "--", str(work / "recording")],
                       cwd=consumer, env=env, check=True)


def read_file(archive, path):
    member = archive.getmember(path)
    if not member.isfile():
        raise SystemExit(f"expected a regular file in package: {path}")
    return archive.extractfile(member).read()


if __name__ == "__main__":
    main()
