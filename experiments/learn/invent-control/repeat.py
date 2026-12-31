"""Post-result stability study. Same compiled worker, 32 new independent curricula."""

import sys, json, subprocess, tempfile, random, shutil
from pathlib import Path
import oracle

sys.path.insert(0, "../control")
from campaign import stream


def row(seed, f):
    x = stream(seed, f)
    return [(x >> i) & 1 for i in range(64)]


def banks(seed, n):
    return [
        [row(seed + 1000 * k + i, f) for i in range(n)]
        for k, f in enumerate(["inside", "cycles", "late"])
    ]


def repeat(exe):
    source = json.load(open("original.json"))
    rows = []
    for j in range(32):
        seed = 500000 + 10000 * j
        r = random.Random(seed)
        arrival = [row(seed + i, "late" if i % 2 else "absent") for i in range(128)]
        r.shuffle(arrival)
        data = dict(
            source=source,
            arrival=arrival,
            external=[r.randrange(64) for _ in range(32)],
            train=banks(seed + 1000, 128),
            check=banks(seed + 5000, 256),
        )
        with tempfile.TemporaryDirectory() as folder:
            p = json.loads(
                subprocess.check_output(
                    [exe, "auto", Path(folder) / "graph"],
                    input=json.dumps(data),
                    text=True,
                )
            )
            if p["detection"]["opened"]:
                hold = dict(
                    pin=p["head"],
                    panels={
                        f: dict(budget=3, rows=rs)
                        for f, rs in zip(
                            ["inside", "cycles", "late"], banks(1000000 + 5000 * j, 512)
                        )
                    },
                    controls={},
                )
                cold = json.loads(
                    subprocess.check_output(
                        [exe, "evaluate", Path(folder) / "graph"],
                        input=json.dumps(hold),
                        text=True,
                    )
                )
                if len(sys.argv) > 2 and p["qualification"]["granted"]:
                    shutil.copyfile(
                        Path(folder) / "graph", Path(sys.argv[2]) / f"granted-{seed}.db"
                    )
        item = dict(seed=seed, witnesses=p["detection"]["positive"])
        if p["detection"]["opened"]:
            item.update(
                choice=p["search"]["selected"]["policy"],
                free=p["search"]["unrestricted"]["policy"],
                granted=p["qualification"]["granted"],
                pin=p["head"],
                checks={
                    k: dict(
                        children=z["deployed"]["children"][:2],
                        recoveries=z["deployed"]["recoveries"][:2],
                        net=z["deployed"]["total"]["net"]
                        - z["original"]["total"]["net"],
                    )
                    for k, z in cold["panels"].items()
                },
            )
        rows.append(item)
    # No law information in any fit. Assess all proposals after the last fit.
    ps = sorted(
        {oracle.base}
        | {tuple(v[k]) for v in rows if "choice" in v for k in ("choice", "free")}
    )
    vals = dict(
        zip(
            ps,
            zip(
                oracle.family(ps, 12, 25),
                oracle.family(ps, 12, 25, True),
                oracle.family(ps, 44, 16),
            ),
        )
    )

    def success(p):
        ref = vals[oracle.base]
        return (
            p[2][2] > 0
            and all(y[m] >= x[m] for x, y in zip(ref, p) for m in (1, 2))
            and sum(y[0] - x[0] for x, y in zip(ref, p)) > 0
        )

    for v in rows:
        if "choice" in v:
            for k in ("choice", "free"):
                v[k + "_preserves"] = success(vals[tuple(v[k])])
    return rows


if __name__ == "__main__":
    print(json.dumps(repeat(sys.argv[1]), indent=2))
