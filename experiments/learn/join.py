"""Matched join control after discovery of the stronger complete-table baseline."""

from statistics import median
import json
import argparse
import platform
from pathlib import Path
from novel import build, process


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--time", type=Path)
    options = parser.parse_args()
    exe = build()
    report = []
    times = []
    for unknown in [0, 1, 5, 10, 50, 100]:
        names = ["learned", "complete"]
        ref = {}
        for name in names:
            ref[name] = process([exe, "join", name, str(unknown), "audit"])[0]
            report.append(
                dict(
                    missing=unknown,
                    arm=name,
                    totals={k: sum(row[k] for row in ref[name]) for k in ref[name][0]},
                )
            )
        if options.time:
            reps = 8 if unknown < 50 else 2
            samples = []
            for j in range(8):
                run = {}
                for arm in names[:: 1 if j % 2 == 0 else -1]:
                    output, cpu, _ = process(
                        [exe, "join", arm, str(unknown), str(reps)]
                    )
                    if output != [{**r, "held_exact": 0} for r in ref[arm]]:
                        raise ValueError("matched join changed results")
                    run[arm] = cpu / reps
                samples.append(run)
            ratios = [r["learned"] / r["complete"] for r in samples]
            times.append(
                dict(
                    missing=unknown,
                    reps=reps,
                    median_ms={arm: median(r[arm] for r in samples) for arm in names},
                    ratio=median(ratios),
                    wins=sum(v < 1 for v in ratios),
                    samples=samples,
                )
            )
    if options.time:
        options.time.write_text(
            json.dumps(dict(platform=platform.platform(), cells=times), indent=2) + "\n"
        )
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
