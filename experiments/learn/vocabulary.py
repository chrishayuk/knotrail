"""Independent BENCH-037–044 replay and opt-in process measurements."""

import argparse
import hashlib
import json
import os
import platform
import subprocess
import tempfile
import time
from pathlib import Path
from statistics import median

BASE = Path(__file__).resolve().parent
FAMILIES = ("Stable", "Drift", "Independent")
POLICIES = ("Fresh", "Joint", "Passive", "Separate", "Alternate(1)")


def executable():
    cargo = ["cargo", "+1.88.0"]
    flags = ["--offline", "--locked", "--manifest-path", str(BASE / "Cargo.toml")]
    subprocess.run(
        [*cargo, "build", "--release", "--bin", "vocabulary", *flags], check=True
    )
    config = json.loads(
        subprocess.check_output(
            [*cargo, "metadata", "--no-deps", "--format-version", "1", *flags]
        )
    )
    return Path(config["target_directory"]) / "release" / "vocabulary"


def audit(data, phase):
    raw = json.loads(data)
    groups = {}
    for row in raw:
        key = row["family"] + "/" + row["policy"]
        groups.setdefault(key, []).append(row)
    first = 113 if phase == "dev" else 129
    assert len(groups) == 63
    summary = {}
    for key, rows in groups.items():
        assert [r["seed"] for r in rows] == list(range(first, first + 16))
        stats = {"bytes": rows[0]["bytes"]}
        for k, x in rows[0].items():
            if k in ("policy", "family", "seed", "bytes"):
                continue
            stats[k] = (
                [sum(col) for col in zip(*(r[k] for r in rows), strict=True)]
                if isinstance(x, list)
                else sum(r[k] for r in rows)
            )
        assert sum(stats["by_block"]) == sum(stats["by_depth"]) == stats["labels"]
        assert sum(stats["correct_by_block"]) == stats["exact"]
        if not key.endswith("/Trust"):
            assert stats["exact"] == 16000
        stats["range"] = [
            min(r["labels"] for r in rows),
            max(r["labels"] for r in rows),
        ]
        summary[key] = stats
    for f in FAMILIES:
        fresh = summary[f + "/Fresh"]
        assert fresh["by_depth"] == [144000, 216000, 288000, 360000]
        for policy in ("Passive", "Withhold(1)"):
            assert summary[f + "/" + policy]["labels"] == fresh["labels"]
        joint = summary[f + "/Joint"]
        assert joint == summary[f + "/Prefix(6)"] == summary[f + "/Bounded(320)"]
        assert joint["labels"] == fresh["labels"] + joint["checks"] - 12 * (
            joint["checks"] - joint["rejected"]
        )
    for n in [1, 10]:
        assert (
            summary[f"Stable/Alternate({n})"]["labels"]
            == summary["Stable/Joint"]["labels"]
        )
    return {
        "phase": phase,
        "rows_sha256": hashlib.sha256(data).hexdigest(),
        "results": summary,
    }


def measure(args):
    with tempfile.TemporaryFile() as sink:
        start = time.perf_counter_ns()
        with subprocess.Popen(args, stdout=sink) as child:
            _, status, r = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise RuntimeError((args, child.returncode))
        elapsed = time.perf_counter_ns() - start
        sink.seek(0)
        output = json.load(sink)
        return {
            **output,
            "cpu_ns": round((r.ru_utime + r.ru_stime) * 1e9),
            "wall_ns": elapsed,
            "peak_bytes": r.ru_maxrss * (1 if platform.system() == "Darwin" else 1024),
        }


def timings(exe, reference, repeats, rounds, batch):
    result = {}
    for family in FAMILIES:
        for interface in ("batch",) if batch else ("sparse", "dense"):
            policies = POLICIES[:2] if batch else POLICIES
            runs = {p: [] for p in policies}
            for i in range(rounds):
                j = i % len(policies)
                order = policies[j:] + policies[:j]
                for p in order:
                    row = measure([exe, "confirm", family, p, interface, str(repeats)])
                    expected = reference[family + "/" + p]
                    for k in ["labels", "exact"]:
                        assert row[k] == expected[k] * repeats
                    runs[p].append(row)
            baseline = runs["Fresh"]
            for p, samples in runs.items():
                differences = [
                    x["cpu_ns"] - y["cpu_ns"]
                    for x, y in zip(samples, baseline, strict=True)
                ]
                saved = baseline[0]["labels"] - samples[0]["labels"]
                result["/".join([family, interface, p])] = {
                    "samples": samples,
                    "medians": {k: median(t[k] for t in samples) for k in samples[0]},
                    "paired_cpu_change_pct": median(
                        100 * d / b["cpu_ns"]
                        for d, b in zip(differences, baseline, strict=True)
                    ),
                    "faster": sum(d < 0 for d in differences),
                    "crossover_ns": max(0, median(differences) / saved)
                    if saved > 0
                    else None,
                }
    return {
        "platform": platform.platform(),
        "machine": platform.machine(),
        "repeats": repeats,
        "rounds": rounds,
        "results": result,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=["dev", "confirm", "timing", "batch"])
    parser.add_argument("--rows", type=Path)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--repeat", type=int, default=12)
    opts = parser.parse_args()
    exe = executable()
    if opts.phase in ("timing", "batch"):
        ref = json.loads((BASE / "reports/vocabulary/confirm.json").read_text())
        result = timings(
            exe, ref["results"], opts.repeat, opts.rounds, opts.phase == "batch"
        )
    else:
        raw = subprocess.check_output([exe, opts.phase])
        result = audit(raw, opts.phase)
        if opts.rows:
            opts.rows.write_bytes(raw)
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
