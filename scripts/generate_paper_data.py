#!/usr/bin/env python3
"""Generate exactly the CSV files consumed by the paper's plots."""

from __future__ import annotations

import argparse
import csv
import math
import re
from pathlib import Path


FIXED_BACKENDS = {
    "hashmap": "hashmap_us",
    "OSAM fixed": "osam_us",
    "obliviouslabs/ParOMap": "obliviouslabs_us",
    "H2O2RAM": "h2o2ram_us",
}

SOTA_BACKENDS = {
    "Path OSAM": ("ours_dram", "ours_dram_mem"),
    "Sharded OSAM": ("ours_dram", "ours_dram_mem"),
    "Raw HashMap (Non-Oblivious)": ("hashmap", "hashmap_mem"),
    "obliviouslabs/ParOMap": ("obliviouslabs_dram", "obliviouslabs_mem"),
    "H2O2RAM": ("h2o2ram_dram", "h2o2ram_mem"),
}

ZA_RE = re.compile(r"Z=(\d+), A=(\d+)")


def read_csv(path: Path) -> list[dict[str, str]]:
    with path.open(newline="") as handle:
        return list(csv.DictReader(handle))


def write_csv(path: Path, fieldnames: list[str], rows: list[dict[str, object]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=fieldnames, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def generate_fixed_scaling(results_dir: Path, output_dir: Path) -> None:
    raw = read_csv(results_dir / "fixed_scaling.csv")
    grouped: dict[int, dict[str, float]] = {}
    for row in raw:
        # The HashMap baseline has no ORAM capacity and reports zero in the
        # final_capacity field. FixedScaling uses a 50% load, so recover the
        # common requested capacity from twice the domain size instead.
        capacity = 2 * int(row["size"])
        column = FIXED_BACKENDS[row["backend"]]
        grouped.setdefault(capacity, {})[column] = float(row["us_per_op"])

    output = []
    for capacity in sorted(grouped):
        values = grouped[capacity]
        hashmap = values["hashmap_us"]
        output.append(
            {
                "capacity_log2": capacity.bit_length() - 1,
                "hashmap_us": f"{hashmap:.4f}",
                "osam_us": f"{values['osam_us']:.3f}",
                "obliviouslabs_us": f"{values['obliviouslabs_us']:.3f}",
                "h2o2ram_us": f"{values['h2o2ram_us']:.3f}",
                "osam_overhead": f"{values['osam_us'] / hashmap:.2f}",
                "obliviouslabs_overhead": (
                    f"{values['obliviouslabs_us'] / hashmap:.2f}"
                ),
                "h2o2ram_overhead": f"{values['h2o2ram_us'] / hashmap:.2f}",
            }
        )

    write_csv(
        output_dir / "oram_fixed_capacity_scaling.csv",
        [
            "capacity_log2",
            "hashmap_us",
            "osam_us",
            "obliviouslabs_us",
            "h2o2ram_us",
            "osam_overhead",
            "obliviouslabs_overhead",
            "h2o2ram_overhead",
        ],
        output,
    )


def generate_sota(results_dir: Path, base_data_dir: Path, output_dir: Path) -> None:
    base_path = base_data_dir / "oram_state_of_the_art.csv"
    with base_path.open(newline="") as handle:
        reader = csv.DictReader(handle)
        fieldnames = list(reader.fieldnames or [])
        output = list(reader)
    by_core = {int(row["cores"]): row for row in output}

    for raw in read_csv(results_dir / "state_of_the_art.csv"):
        backend = raw["backend"]
        if backend not in SOTA_BACKENDS:
            continue
        core = int(raw["cores"])
        time_column, memory_column = SOTA_BACKENDS[backend]
        row = by_core[core]
        row[time_column] = f"{float(raw['us_per_op']):.3f}"
        row[memory_column] = f"{int(raw['tree_bytes']) / 1_000_000:.1f}"

    write_csv(output_dir / "oram_state_of_the_art.csv", fieldnames, output)


def generate_za(results_dir: Path, output_dir: Path) -> None:
    grouped: dict[tuple[str, int], list[tuple[int, str, str]]] = {}
    for row in read_csv(results_dir / "z_a_sweep.csv"):
        match = ZA_RE.search(row["backend"])
        if not match:
            raise ValueError(f"cannot parse Z/A from {row['backend']!r}")
        z, interval = (int(value) for value in match.groups())
        if z not in (16, 32, 64):
            continue
        distribution = "uniform" if row["distribution"] == "uniform" else "zipf"
        successful = row["correctness"].startswith("ok:")
        latency = f"{float(row['us_per_op']):.6f}" if successful else "nan"
        peak_stash = f"{float(row['peak_stash']):.1f}" if successful else "256"
        grouped.setdefault((distribution, z), []).append(
            (interval, latency, peak_stash)
        )

    for (distribution, z), values in grouped.items():
        rows = [
            {
                "evict_interval": interval,
                "us_per_op_completed": latency,
                "peak_stash": peak_stash,
            }
            for interval, latency, peak_stash in sorted(values)
        ]
        write_csv(
            output_dir / f"oram_za_{distribution}_z{z}.csv",
            ["evict_interval", "us_per_op_completed", "peak_stash"],
            rows,
        )


def parse_trace(
    log_path: Path,
) -> tuple[
    dict[str, list[dict[str, str]]],
    dict[str, dict[int, int]],
    dict[str, list[dict[str, str]]],
]:
    epochs: dict[str, list[dict[str, str]]] = {}
    distinct: dict[str, dict[int, int]] = {}
    windows: dict[str, list[dict[str, str]]] = {}
    for line in log_path.read_text().splitlines():
        if not line.startswith("TRACE|"):
            continue
        parts = line.split("|")
        kind = parts[1]
        values = dict(part.split("=", 1) for part in parts[2:])
        distribution = values["dist"]
        if kind == "epoch":
            key = "fixed" if values["label"] == "oram-fixed" else distribution
            epochs.setdefault(key, []).append(values)
        elif kind == "window":
            key = "fixed" if values["label"] == "oram-fixed" else distribution
            windows.setdefault(key, []).append(values)
        elif kind == "distinct" and values["label"] == "oram-resizing":
            distinct.setdefault(distribution, {})[int(values["n"])] = int(values["d"])
    return epochs, distinct, windows


def trace_name(distribution: str) -> str:
    if distribution == "zipf_s=1.3":
        return "zipf"
    return distribution


def generate_resize_trace(resize_log: Path, output_dir: Path) -> None:
    epochs, distinct, windows = parse_trace(resize_log)

    fixed = epochs["fixed"]
    if len(fixed) != 1:
        raise ValueError(f"expected one fixed epoch, found {len(fixed)}")
    fixed_us = float(fixed[0]["us"])
    fixed_end = int(fixed[0]["end"])
    write_csv(
        output_dir / "oram_resize_epoch_fixed.csv",
        ["x", "y"],
        [
            {"x": 1, "y": f"{fixed_us:.2f}"},
            {"x": fixed_end, "y": f"{fixed_us:.2f}"},
        ],
    )

    for distribution, entries in epochs.items():
        if distribution == "fixed":
            continue
        name = trace_name(distribution)
        if name not in {"uniform", "zipf"}:
            continue
        capacity_rows: list[dict[str, object]] = [
            {"x": 1, "y": int(entries[0]["cap"]).bit_length() - 1}
        ]
        for previous, current in zip(entries, entries[1:]):
            x = int(previous["end"])
            capacity_rows.append(
                {"x": x, "y": int(current["cap"]).bit_length() - 1}
            )
        end = int(entries[-1]["end"])
        capacity_rows.append(
            {"x": end, "y": int(entries[-1]["cap"]).bit_length() - 1}
        )
        write_csv(
            output_dir / f"oram_resize_epoch_cap_{name}.csv",
            ["x", "y"],
            capacity_rows,
        )

    for distribution, values in distinct.items():
        name = trace_name(distribution)
        if name not in {"uniform", "zipf"}:
            continue
        rows = [
            {"n": n, "log2d": f"{math.log2(d):.4f}"}
            for n, d in sorted(values.items())
        ]
        write_csv(
            output_dir / f"oram_resize_distinct_{name}.csv",
            ["n", "log2d"],
            rows,
        )

    for distribution, entries in windows.items():
        if distribution == "fixed":
            continue
        name = trace_name(distribution)
        if name not in {"uniform", "zipf"}:
            continue
        clean_entries: list[dict[str, object]] = []
        for index, entry in enumerate(entries):
            # The last batch before a capacity change includes the synchronous
            # allocation. It is neither a clean stable nor sweep measurement;
            # the all-in benchmark result still includes it.
            if index + 1 < len(entries) and entries[index + 1]["cap"] != entry["cap"]:
                continue
            clean_entries.append(entry)

        # Collapse consecutive windows in the same execution state and
        # capacity into one plateau. Boundary windows are excluded from the
        # measured level above; visually assign their short interval to the
        # following activation sweep so the time series remains continuous.
        timeline_groups: list[list[dict[str, object]]] = []
        for entry in clean_entries:
            if (
                timeline_groups
                and timeline_groups[-1][-1]["phase"] == entry["phase"]
                and timeline_groups[-1][-1]["cap"] == entry["cap"]
            ):
                timeline_groups[-1].append(entry)
            else:
                timeline_groups.append([entry])

        timeline_segments: list[dict[str, object]] = []
        for phase_windows in timeline_groups:
            measured_ops = sum(
                int(entry["end"]) - int(entry["start"])
                for entry in phase_windows
            )
            weighted_us = sum(
                float(entry["us"])
                * (int(entry["end"]) - int(entry["start"]))
                for entry in phase_windows
            ) / measured_ops
            timeline_segments.append(
                {
                    "start": int(phase_windows[0]["start"]),
                    "end": int(phase_windows[-1]["end"]),
                    "y": weighted_us,
                }
            )

        if timeline_segments:
            timeline_segments[0]["start"] = 0
            for previous, current in zip(
                timeline_segments, timeline_segments[1:]
            ):
                current["start"] = previous["end"]
            timeline_rows = [
                {
                    "x": int(segment["start"]),
                    "y": f"{float(segment['y']):.2f}",
                }
                for segment in timeline_segments
            ]
            timeline_rows.append(
                {
                    "x": int(timeline_segments[-1]["end"]),
                    "y": f"{float(timeline_segments[-1]['y']):.2f}",
                }
            )
            write_csv(
                output_dir / f"oram_resize_timeline_{name}.csv",
                ["x", "y"],
                timeline_rows,
            )


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--results-dir", type=Path, required=True)
    parser.add_argument("--resize-log", type=Path, required=True)
    parser.add_argument("--base-data-dir", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()

    generate_fixed_scaling(args.results_dir, args.output_dir)
    generate_sota(args.results_dir, args.base_data_dir, args.output_dir)
    generate_za(args.results_dir, args.output_dir)
    generate_resize_trace(args.resize_log, args.output_dir)


if __name__ == "__main__":
    main()
