"""Repeat fresh grid processes per size and report medians.

Build the release example first. Pass several executables to compare builds.
Runs are interleaved so that host drift affects every build alike.
"""
import argparse
import json
import os
import platform
from pathlib import Path
import statistics
import subprocess
import sys

if sys.platform not in ("darwin", "linux"):
    raise SystemExit("Peak RSS units supported on macOS and Linux")
UNITS = (("ns", 1e-6), ("µs", 1e-3), ("ms", 1.0), ("s", 1e3))


def millis(text):
    for unit, scale in UNITS:
        if text.endswith(unit):
            return float(text[: -len(unit)]) * scale
    raise SystemExit(f"unknown duration {text}")


def run(exe, size):
    with subprocess.Popen([exe, str(size)], stdout=subprocess.PIPE, encoding="utf-8") as proc:
        row = proc.stdout.read()
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        if proc.returncode:
            raise SystemExit(proc.returncode)
    fields = dict(pair.split("=", 1) for pair in row.split())
    if fields["nodes"] != str(size):
        raise SystemExit("incomplete result")
    fields["rss_bytes"] = usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024)
    return fields


default = Path(__file__).resolve().parents[1] / "target/release/examples/grid"
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument("exe", nargs="*", type=Path, default=[default])
cli.add_argument("--repeat", type=int, default=5)
cli.add_argument("--sizes", default="1000,10000,100000")
args = cli.parse_args()
args.exe = [exe.resolve() for exe in args.exe]
if args.repeat < 1:
    cli.error("--repeat must be positive")
for size in map(int, args.sizes.split(",")):
    rows = {exe: [] for exe in args.exe}
    for turn in range(args.repeat):
        for exe in args.exe if turn % 2 == 0 else args.exe[::-1]:
            rows[exe].append(run(exe, size))
    for exe, runs in rows.items():
        out = dict(build=exe.name, nodes=size, runs=args.repeat,
                   snapshot=int(runs[0]["snapshot"]), database=int(runs[0]["database"]),
                   rss_bytes=max(r["rss_bytes"] for r in runs))
        for name in ("encode", "revise", "reopen", "walks_10000"):
            xs = [millis(r[name]) for r in runs]
            out[name] = dict(median=round(statistics.median(xs), 3),
                             min=round(min(xs), 3), max=round(max(xs), 3))
        print(json.dumps(dict(out, system=platform.system(), arch=platform.machine())))
