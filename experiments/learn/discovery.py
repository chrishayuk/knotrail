"""BENCH-021/022. Use --time to collect machine measurements."""

import argparse
import json
import platform
import resource
import subprocess
from pathlib import Path
from statistics import median
from time import perf_counter_ns


def timed(exe, arm, n, repeats):
    def cpu():
        r = resource.getrusage(resource.RUSAGE_CHILDREN)
        return r.ru_utime + r.ru_stime

    start_cpu = cpu()
    start = perf_counter_ns()
    args = ["time", arm, str(n), str(repeats)] if n else ["context", arm]
    result = subprocess.check_output([exe, *args])
    ns = perf_counter_ns() - start
    seconds = cpu() - start_cpu
    return {
        "arm": arm,
        "cpu_us": round(seconds * 1e6 / repeats, 3),
        "wall_us": round(ns / 1e3 / repeats, 3),
    }, json.loads(result)


def experiment(exe):
    names = ["scan", "core", "dense", "fresh"]
    order = [0, 1, 3, 2]
    data = []
    for n, repeats in [
        (1, 6000),
        (2, 2500),
        (4, 400),
        (8, 80),
        (10, 40),
        (25, 15),
        (50, 7),
        (100, 4),
    ]:
        work = {a: timed(exe, a, n, 1)[1] for a in names}
        if not work["core"] == work["dense"] == work["scan"]:
            raise ValueError(work)
        samples = []
        for i in range(12):
            row = {}
            for j in order:
                a = names[(i + j) % 4]
                run, check = timed(exe, a, n, repeats)
                if work[a] != check:
                    raise ValueError(check)
                row[a] = run
            samples.append(row)

        def ratios(a, b):
            return [r[a]["cpu_us"] / r[b]["cpu_us"] for r in samples]

        stats = {}
        for a in names:
            base = ratios(a, "scan")
            stats[a] = dict(
                cpu_us=median(r[a]["cpu_us"] for r in samples),
                ratio_scan=median(base),
                wins_scan=sum(r < 1 for r in base),
                ratio_fresh=median(ratios(a, "fresh")),
            )
        data.append(
            dict(stages=n, repeats=repeats, work=work, summary=stats, samples=samples)
        )
    return dict(
        platform=platform.platform(), machine=platform.machine(), measurements=data
    )


def context(exe):
    names = ["recent", "indexed", "context", "exhaustive"]
    outputs = {a: timed(exe, a, 0, 1)[1] for a in names}
    for indexed, direct in zip(outputs["indexed"], outputs["context"], strict=True):
        for k in ["promotion_and_decisions", "successes"]:
            if indexed[k] != direct[k]:
                raise ValueError(k)
    rows = []
    for i in range(12):
        row = {}
        for j in (0, 1, 3, 2):
            a = names[(i + j) % 4]
            run, check = timed(exe, a, 0, 1)
            if outputs[a] != check:
                raise ValueError(a)
            row[a] = run
        rows.append(row)
    totals = {}
    for name, records in outputs.items():
        totals[name] = {
            "cpu_ms": median(r[name]["cpu_us"] for r in rows) / 1000,
            "exact": sum(r["totals"]["exact"] for r in records),
            "prior_visits": sum(r["totals"]["prior_programs_tested"] for r in records),
            "extra_primitives": sum(
                r["totals"]["context_work"]["primitives"] for r in records
            ),
            "search_primitives": sum(r["totals"]["search_primitives"] for r in records),
            "cpu_vs_indexed": median(
                r[name]["cpu_us"] / r["indexed"]["cpu_us"] for r in rows
            ),
        }
    return dict(platform=platform.platform(), totals=totals, samples=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--time", action="store_true")
    parser.add_argument("--context-time", action="store_true")
    args = parser.parse_args()
    cmd = ["cargo", "+1.88.0"]
    flags = ["--locked", "--offline"]
    subprocess.run(
        [*cmd, "build", "--release", "--bin", "discovery", *flags], check=True
    )
    meta = json.loads(
        subprocess.check_output(
            [*cmd, "metadata", "--no-deps", "--format-version", "1", *flags]
        )
    )
    exe = Path(meta["target_directory"]) / "release" / "discovery"
    report = json.loads(subprocess.check_output([exe, "audit"]))
    if args.time:
        report.update(experiment(exe))
    if args.context_time:
        report["context"] = context(exe)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
