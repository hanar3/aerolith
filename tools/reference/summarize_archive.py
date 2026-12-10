#!/usr/bin/env python3
"""Validate paired Archive trials and print median payload throughput in MiB/s."""

import argparse
from collections import defaultdict
import csv
from pathlib import Path
from statistics import median


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    args = parser.parse_args()
    measurements = defaultdict(dict)
    totals = {}
    with args.csv.open(newline="") as source:
        for row in csv.DictReader(source):
            sync, payload, trial = (int(row[k]) for k in ("sync", "payload_bytes", "trial"))
            archive = row["archive"]
            key = sync, payload, archive
            workload = sync, payload
            total = int(row["messages"]), int(row["logical_bytes"])
            if totals.setdefault(workload, total) != total or trial in measurements[key]:
                parser.error("trials are duplicated or use different message or logical byte counts")
            if min(*total, payload, trial) <= 0 or sync not in (0, 1) or archive not in ("java", "rust"):
                parser.error("invalid trial configuration")
            durations = [int(row[phase]) for phase in ("record_ns", "replay_ns")]
            if min(durations) <= 0:
                parser.error("invalid trial duration")
            measurements[key][trial] = [total[0] * payload * 1e9 / (1024**2 * ns) for ns in durations]
    if not measurements:
        parser.error("no measurements")
    reference_trials = set(next(iter(measurements.values())))
    print("| Sync level | Payload (B) | Java record | Rust record | Java replay | Rust replay |")
    print("| --- | ---: | ---: | ---: | ---: | ---: |")
    for sync, payload in sorted({(sync, payload) for sync, payload, _ in measurements}):
        series = [measurements[sync, payload, archive] for archive in ("java", "rust")]
        if any(set(arm) != reference_trials for arm in series):
            parser.error("missing trial or unmatched comparison")
        values = [median(pair[phase] for pair in arm.values()) for phase in range(2) for arm in series]
        print(f"| {sync} | {payload:,} | " + " | ".join(f"{value:,.1f}" for value in values) + " |")


if __name__ == "__main__":
    main()
