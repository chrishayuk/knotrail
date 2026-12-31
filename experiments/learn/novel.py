"""Offline deterministic checks. Machine timings are opt-in."""

import argparse
import hashlib
import json
import os
import platform
import subprocess
import tempfile
from pathlib import Path
from statistics import median


def build():
    base = ["cargo", "+1.88.0"]
    flags = [
        "--offline",
        "--locked",
        "--manifest-path",
        str(Path(__file__).with_name("Cargo.toml")),
    ]
    subprocess.run([*base, "build", "--release", "--bin", "novel", *flags], check=True)
    config = json.loads(
        subprocess.check_output(
            [*base, "metadata", *flags, "--no-deps", "--format-version", "1"]
        )
    )
    return Path(config["target_directory"]) / "release" / "novel"


def process(args):
    with tempfile.TemporaryFile() as output:
        with subprocess.Popen(args, stdout=output) as child:
            _, status, r = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise RuntimeError((args, child.returncode))
        output.seek(0)
        return (
            json.load(output),
            round((r.ru_utime + r.ru_stime) * 1000, 4),
            r.ru_maxrss * (1 if platform.system() == "Darwin" else 1024),
        )


def label(row):
    a = row
    return f"{a['family']}/{a['policy']}/{a['width']}/{a['budget']}/{a['corrupt']}"


def audit(exe, phase):
    data = subprocess.check_output([exe, phase])
    result = {}
    work = {}
    for row in json.loads(data)["rows"]:
        key = label(row)
        costs = [h["work"] for h in row["histories"]]
        work[key] = costs
        total = {k: sum(c[k] for c in costs) for k in costs[0]}
        tape = "".join(h["tape"] for h in row["histories"])
        if (
            total["held_exact"] != tape.count("1")
            or total["certificates"] != total["held_exact"]
        ):
            raise ValueError(key)
        result[key] = {
            **total,
            "n": len(tape),
            "tape_sha256": hashlib.sha256(tape.encode()).hexdigest(),
        }
    for width, k in [(2, 16), (4, 2)]:
        a = result[f"Novel/Context/{width}/{k}/0"]
        b = result[f"Novel/OrderOnly/{width}/{k}/0"]
        if (
            any(a[j] != b[j] for j in a if j not in ("parent_winners", "prior_calls"))
            or b["prior_calls"]
        ):
            raise ValueError("execution intervention changed acquisition")
    return {"sha256": hashlib.sha256(data).hexdigest(), "cells": result}, work


def scaling(exe, timing):
    parity = []
    samples = []
    for n in [100, 1000, 10000, 100000]:
        for width, mode in [(2, "normal"), (4, "normal"), (2, "crowd")]:
            args = [exe, "scale", str(n), str(width), mode]
            row = json.loads(subprocess.check_output([*args, "audit"]))
            parity.append(row)
            if timing:
                for _ in range(3):
                    s, _, rss = process([*args, "time"])
                    if any(s[k] != v for k, v in row.items()):
                        raise ValueError(s)
                    samples.append(
                        dict(
                            n=n,
                            width=width,
                            mode=mode,
                            build_ms=s["build_ns"] / 1e6,
                            lookup_us=s["lookup_ns"] / 4096000,
                            peak_bytes=rss,
                        )
                    )
    return parity, samples


def clock(exe, work):
    names = {
        "fresh": "Fresh/2/16",
        "uncapped": "Uncapped/2/16",
        "recent": "Recent/2/16",
        "context": "Context/2/16",
        "context-4": "Context/4/2",
        "all-4": "AllPairs/4/2",
        "order-4": "OrderOnly/4/2",
        "join-4": "Join/4/2",
    }

    def once(name):
        data, cpu, rss = process([exe, "time", name])
        ref = work["Novel/" + names[name] + "/0"]
        for x, y in zip(data, ref, strict=True):
            if x != {**y, "held_exact": 0}:
                raise ValueError((name, x, y))
        return dict(name=name, cpu_ms=cpu, peak_bytes=rss)

    for name in names:
        once(name)
    samples = [
        [once(list(names)[(i + j) % 8]) for j in [0, 1, 7, 2, 6, 3, 5, 4]]
        for i in range(8)
    ]
    summary = {}
    for name, key in names.items():
        successes = sum(r["held_exact"] for r in work["Novel/" + key + "/0"])
        ms = median(s["cpu_ms"] for row in samples for s in row if s["name"] == name)
        summary[name] = dict(
            exact=successes,
            cpu_ms=ms,
            us_per_extension=ms * 1000 / successes,
            us_per_success_including_base=ms * 1000 / (1600 + successes),
        )
    return dict(summary=summary, samples=samples)


def main():
    a = argparse.ArgumentParser(description=__doc__)
    a.add_argument("--time", type=Path)
    args = a.parse_args()
    exe = build()
    stage, _ = audit(exe, "study")
    check, work = audit(exe, "confirm")
    scale, samples = scaling(exe, args.time)
    if args.time:
        stats = clock(exe, work)
        args.time.write_text(
            json.dumps(
                dict(platform=platform.platform(), scale=samples, economics=stats),
                indent=2,
            )
            + "\n"
        )
    print(
        json.dumps(dict(development=stage, confirmation=check, scale=scale), indent=2)
    )


if __name__ == "__main__":
    main()
