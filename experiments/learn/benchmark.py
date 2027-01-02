"""Time native workloads in fresh processes on Linux and macOS. Standard library only."""

import argparse
import json
import os
import platform
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent
SCALES = ["small", "medium", "large"]


def sample(exe, scale):
    with tempfile.TemporaryDirectory() as work, tempfile.TemporaryFile() as output:
        directory = Path(work) / "checkpoint"
        with subprocess.Popen([exe, "cost", scale, directory], stdout=output) as p:
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            if p.returncode:
                raise subprocess.CalledProcessError(p.returncode, p.args)
        output.seek(0)
        result = json.load(output)
        result["peak_bytes"] = usage.ru_maxrss * (
            1 if sys.platform == "darwin" else 1024
        )
        # Test in a second process after the writer exits. Include Core verification.
        data = result["storage"]
        resumed = json.loads(
            subprocess.check_output([exe, "resume", directory, data["parent"]])
        )
        if resumed["next"] != data["verified_reload"]["next"]:
            raise ValueError("continued commit changed after process exit")
        data["process_reload"] = resumed
        return result


def metrics(row):
    q, s, i = row["qualification"], row["storage"], row["intervention"]
    n, k = row["observations"], i["opportunities"]
    return {
        "observations_per_s": n * 1e9 / row["fit_ns"],
        "rules_per_s": row["acquired"] * 1e9 / row["fit_ns"],
        "integer_pairs_per_s": n * 1e9 / q["integer_ns"],
        "real_pairs_per_s": n * 1e9 / q["float_ns"],
        "withhold_us": i["withhold_ns"] / (1000 * k),
        "direct_pair_us": i["two_direct_sessions_ns"] / (1000 * k),
        "direct_four_us": i["four_direct_sessions_ns"] / (1000 * k),
        "compare_us": i["compare_ns"] / (1000 * k),
        "replay_increment_us": (
            i["four_direct_sessions_ns"] - i["two_direct_sessions_ns"]
        )
        / (1000 * k),
        "coordination_increment_us": (i["compare_ns"] - i["four_direct_sessions_ns"])
        / (1000 * k),
        "checkpoint_bytes_per_rule": s["bytes_per_rule"],
        "revise_us": s["in_memory_revise_ns"] / (1000 * s["revisions"]),
        "reopen_ms": s["process_reload"]["reopen_ns"] / 1e6,
        "continue_us": s["process_reload"]["continue_ns"] / 1000,
        "peak_mib": row["peak_bytes"] / 2**20,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scale", choices=SCALES + ["all"], default="small")
    parser.add_argument("--repeat", type=int, default=3)
    args = parser.parse_args()
    if not 1 <= args.repeat <= 100 or sys.platform not in ("darwin", "linux"):
        parser.error("Requires Linux or macOS and 1 to 100 repetitions")
    common = ["--locked", "--offline"]
    subprocess.run(
        ["cargo", "build", *common, "--release", "--bin", "native"],
        cwd=ROOT,
        check=True,
    )
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", *common, "--format-version", "1", "--no-deps"],
            cwd=ROOT,
        )
    )
    exe = Path(metadata["target_directory"]) / "release/native"
    scales = SCALES if args.scale == "all" else [args.scale]
    runs = {s: [] for s in scales}
    for rep in range(args.repeat):
        for scale in scales[:: 1 if rep % 2 == 0 else -1]:
            runs[scale].append(sample(exe, scale))
    summaries = {}
    for scale, samples in runs.items():
        if len({s["storage"]["tip"] for s in samples}) != 1:
            raise ValueError("nondeterministic final revision")
        records = [metrics(row) for row in samples]
        summaries[scale] = {
            k: statistics.median(v[k] for v in records) for k in records[0]
        }
    print(
        json.dumps(
            dict(
                protocol=1,
                host=platform.system(),
                arch=platform.machine(),
                rust=subprocess.check_output(
                    ["rustc", "-V"], text=True, cwd=ROOT
                ).strip(),
                median=summaries,
                runs=runs,
            ),
            indent=2,
            allow_nan=False,
        )
    )


if __name__ == "__main__":
    main()
