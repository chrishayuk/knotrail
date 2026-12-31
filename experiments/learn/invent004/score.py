"""Read the already frozen schedules and evaluate their counterfactual offers."""

from library import rpc
from freeze import panel
from pathlib import Path
import itertools
import json
import sys
import hashlib

digests = [
    "d6fc26c1b7d2f46cccd488e2db8a18e2f83554a763f3045a0aaeae0c1fb1866f",
    "e9bcf76cda679e05c54cb3b624fa3076409fa4617fdf610bdf8de7a02a42edfb",
]


def score(root):
    plans = {}
    for name, expected in zip(["A", "B"], digests, strict=True):
        data = (root / (name + ".json")).read_bytes()
        assert hashlib.sha256(data).hexdigest() == expected
        plans[name] = json.loads(data)["report"]
    pins = plans["A"]["pins"]
    assert pins == plans["B"]["pins"]
    tasks = [
        pow,
        lambda x, y: x * x + y,
        lambda x, y: x * x * y,
        lambda x, y: 2 * x + 5 * y,
        lambda x, y: 4 * x + 4 * y,
        lambda x, y: 5 * x + y,
    ]
    details = []
    results = []
    for j, f in enumerate(tasks):
        examples = panel(f) if j else [[2, 2, 4], [3, 2, 9], [2, 3, 8], [3, 3, 27]]
        inputs = (
            list(itertools.product(range(7, 17), repeat=2))
            if j
            else list(itertools.product(range(2, 8), range(7, 11)))
        )
        out = rpc(
            root,
            op="study",
            query=dict(kind="evaluate", pins=pins, examples=examples, inputs=inputs),
        )
        assert out["pins"] == pins
        details.append(dict(examples=examples, inputs=inputs, report=out))

        def run(ids, mode="single"):
            rows = [out["direct"]] + [out["offers"][i][mode] for i in ids]
            work = {
                k: sum(r["stats"][k] for r in rows) for k in ["candidates", "visits"]
            }
            valid = [r for r in rows if r["signatures"]]
            # Compare signatures only. Assessment labels never rank the programs.
            if (
                not valid
                or any(r["signatures"] != 1 for r in valid)
                or any(r["signature"] != valid[0]["signature"] for r in valid)
            ):
                return dict(work, ok=0, correct=None)
            chosen = min(valid, key=lambda r: r["grid_cost"])
            hits = sum(
                v == f(*p) for p, (v, _) in zip(inputs, chosen["rows"], strict=True)
            )
            return dict(work, ok=int(hits == len(inputs)), correct=hits)

        singles = [run([i]) for i in range(8)]
        baseline = run([])
        shared = run(range(8), "share")
        assert all(
            r["candidates"] == shared["candidates"] == 1304172 + 415824 for r in singles
        )
        oracle = max(singles, key=lambda r: (r["ok"], -r["visits"]))
        schedules = dict(
            none=[baseline] * 8,
            random=singles,
            recent=[singles[p["recent"]] for p in plans["A"]["choices"]],
            all_shared=[shared] * 8,
            all_full=[run(range(8))] * 8,
            oracle=[oracle] * 8,
        )
        for name, plan in plans.items():
            for arm in ["context", "learned", "diversity"]:
                schedules[arm + name] = [singles[p[arm]] for p in plan["choices"]]
        stats = {
            k: [sum(r["ok"] for r in v), sum(r["visits"] for r in v) / 8]
            for k, v in schedules.items()
        }
        results.append(dict(singles=singles, stats=stats))
    (root / "matrix.json").write_text(json.dumps(details, indent=2) + "\n")
    summary = {
        arm: dict(
            success=[r["stats"][arm][0] for r in results],
            total=sum(r["stats"][arm][0] for r in results),
            visits=sum(r["stats"][arm][1] for r in results),
        )
        for arm in results[0]["stats"]
    }
    print(json.dumps(summary, indent=2))
    (root / "decision.json").write_text(
        json.dumps(dict(tasks=results, summary=summary), indent=2) + "\n"
    )


if __name__ == "__main__":
    score(Path(sys.argv[1]))
