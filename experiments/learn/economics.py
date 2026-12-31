"""BENCH-013 offline work audit. Use --time explicitly for process-level timings."""

import argparse
import collections
import hashlib
import itertools
import json
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ARMS = ("empty", "inherited", "shuffled", "unrelated", "exhaustive", "fresh")
MODES = ("learn", "qualified")
BATCHES = 24


def require(condition, message):
    if not condition:
        raise ValueError(message)


def design():
    """Even-sized Williams square, balanced within rows and by position."""
    cells = list(itertools.product(MODES, ARMS))
    n = len(cells)
    offsets = [0] + [i // 2 + 1 if i % 2 == 0 else -(i // 2 + 1) for i in range(n - 1)]
    rows = [[cells[(r + x) % n] for x in offsets] for r in range(n)]
    for sequence in rows + list(zip(*rows)):
        require(sorted(sequence) == sorted(cells), "position imbalance")
    adjacent = [p for row in rows for p in zip(row, row[1:])]
    require(
        sorted(adjacent) == sorted(itertools.permutations(cells, 2)),
        "carryover imbalance",
    )
    return rows


def build():
    options = ["--locked", "--offline"]
    cargo = ["cargo", "+1.88.0"]
    subprocess.run(
        [
            *cargo,
            "build",
            "--release",
            *options,
            "--bin",
            "cumulative",
            "--bin",
            "economics",
        ],
        check=True,
        cwd=HERE,
    )
    meta = json.loads(
        subprocess.check_output(
            [*cargo, "metadata", *options, "--no-deps", "--format-version", "1"],
            cwd=HERE,
        )
    )
    return Path(meta["target_directory"]) / "release"


def total(rows):
    counts = collections.Counter()
    for row in rows:
        a = row["acquisition"]
        w = a["work"]
        match = a["winner"] is not None
        counts.update(
            attempts=1,
            certificates=int(match),
            certified_exact=int(match and row["target_exact"]),
            failures=int(not match),
            target_exact=int(row["target_exact"]),
            failed_trials=w["candidates"] if not match else 0,
            failed_queries=w["teacher_queries"] if not match else 0,
            held_pairs=row["held_pairs"],
        )
        counts.update({k: v for k, v in w.items() if k != "execution"})
        counts.update(w["execution"])
        for phase in ("assessment_before", "assessment_after"):
            counts.update({"held_" + k: v for k, v in row[phase].items()})
    return dict(counts)


def audit(path):
    baseline = subprocess.check_output([path / "cumulative"])
    prior = json.loads(baseline)
    index = {
        (r["seed"], r["arm"], r["stage"]["stage"]): r["stage"] for r in prior["runs"]
    }
    donors = {(h["seed"], d["stage"]): d for h in prior["fixtures"] for d in h["donor"]}
    raw = subprocess.check_output([path / "economics"])
    data = json.loads(raw)
    work = {}
    for arm in ARMS:
        rows = data[arm]["rows"]
        target = [r for r in rows if not r["donor"]]
        require(
            [(r["seed"], r["stage"]) for r in target]
            == list(itertools.product(range(1, 17), range(1, 9))),
            "missing target",
        )
        require(len(rows) == (256 if arm == "unrelated" else 128), "wrong donor count")
        for row in rows:
            seed, i = row["seed"], row["stage"]
            old = (
                donors[seed, i]
                if row["donor"]
                else index[seed, "exhaustive" if arm == "fresh" else arm, i]
            )
            for k, v in row.items():
                if k in ("seed", "donor", "held_pairs"):
                    continue
                if k == "acquisition" and arm == "fresh":
                    require(
                        v["work"] == old[k]["first_certificate"]
                        and v["winner"] == old[k]["winner"],
                        "fresh drift",
                    )
                    n = len(v["counterexample_ids"])
                    require(
                        v["counterexample_ids"] == old[k]["counterexample_ids"][:n],
                        "wrong evidence order",
                    )
                else:
                    require(old[k] == v, f"replay drift: {arm} {seed} {i} {k}")
        merged = total(rows)
        successes = total(target)["certified_exact"]
        work[arm] = dict(
            all=merged,
            target=total(target),
            donor=total([r for r in rows if r["donor"]]),
            per_stage=[
                total([r for r in target if r["stage"] == i]) for i in range(1, 9)
            ],
            per_certified_exact={k: v / successes for k, v in merged.items()}
            if successes
            else None,
        )
    counts = {a: {k: data[a][k] for k in ["target", "donor"]} for a in ARMS}
    return dict(
        cumulative_sha256=hashlib.sha256(baseline).hexdigest(),
        audit_sha256=hashlib.sha256(raw).hexdigest(),
        work=work,
    ), counts


def sample(exe, mode, arm, n, expected):
    with tempfile.TemporaryFile() as output:
        start = time.perf_counter_ns()
        with subprocess.Popen([exe, arm, mode, str(n)], stdout=output) as child:
            _, status, r = os.wait4(child.pid, 0)
            elapsed = time.perf_counter_ns() - start
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, child.args)
        output.seek(0)
        v = json.load(output)
    require((v["mode"], v["arm"], v["batches"]) == (mode, arm, n), "wrong cell")
    for role in ("target", "donor"):
        for name, value in expected[arm][role].items():
            if mode == "learn" and name in ("held_primitives", "certified_exact"):
                value = 0
            require(v[role][name] == value, f"timed work mismatch: {role} {name}")
    require(
        v["held_ns"] <= v["inner_ns"] and v["donor_ns"] <= v["inner_ns"], "timer bounds"
    )
    require(
        (v["held_ns"] > 0) == (mode == "qualified")
        and (v["donor_ns"] > 0) == (arm == "unrelated"),
        "wrong timer",
    )
    return dict(
        mode=mode,
        arm=arm,
        wall_ns=elapsed,
        user_s=r.ru_utime,
        system_s=r.ru_stime,
        peak_bytes=r.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
        inner_ns=v["inner_ns"],
        held_ns=v["held_ns"],
        donor_ns=v["donor_ns"],
    )


def summarize(samples, counts):
    def metrics(r):
        success = counts[r["arm"]]["target"]["certified_exact"]
        cpu = (r["user_s"] + r["system_s"]) * 1000 / BATCHES
        elapsed = r["wall_ns"] / 1e6 / BATCHES
        return dict(
            process_cpu_ms=cpu,
            process_wall_ms=elapsed,
            inner_ms=r["inner_ns"] / 1e6 / BATCHES,
            held_ms=r["held_ns"] / 1e6 / BATCHES,
            donor_ms=r["donor_ns"] / 1e6 / BATCHES,
            peak_bytes=r["peak_bytes"],
            cpu_us_per_success=cpu * 1000 / success,
            wall_us_per_success=elapsed * 1000 / success,
        )

    rows = [{(r["mode"], r["arm"]): metrics(r) for r in row} for row in samples]
    result = {}
    for mode in MODES:
        summaries = {}
        for arm in ARMS:
            keys = rows[0][mode, arm]
            series = {k: [row[mode, arm][k] for row in rows] for k in keys}
            ratios = {}
            for k, values in series.items():
                if k in ("donor_ms", "held_ms"):
                    continue
                paired = [
                    row[mode, "inherited"][k] / v
                    for row, v in zip(rows, values, strict=True)
                ]
                ratios[k] = dict(
                    median=median(paired),
                    minimum=min(paired),
                    maximum=max(paired),
                    inherited_lower=sum(v < 1 for v in paired),
                )
            summaries[arm] = dict(
                medians={k: median(v) for k, v in series.items()},
                inherited_over_arm=ratios,
            )
        result[mode] = summaries
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--time", action="store_true", help="Run the balanced offline trial"
    )
    args = parser.parse_args()
    if args.time and sys.platform not in ("darwin", "linux"):
        parser.error("wait4 peak RSS units supported on macOS and Linux")
    order = design()
    path = build()
    result, counts = audit(path)
    if args.time:
        exe = path / "economics"
        for mode, arm in order[0]:
            sample(exe, mode, arm, 1, counts)
        samples = [
            [sample(exe, mode, arm, BATCHES, counts) for mode, arm in row]
            for row in order
        ]
        result.update(
            batches=BATCHES,
            platform=platform.platform(),
            machine=platform.machine(),
            python=platform.python_version(),
            rust=subprocess.check_output(["rustc", "+1.88.0", "-Vv"], text=True),
            samples=samples,
            summary=summarize(samples, counts),
        )
    print(json.dumps(result, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
