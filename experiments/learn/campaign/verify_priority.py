"""Check the corrected and transposed teaching tables via the public JSONL protocol."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

worker = Path(sys.argv[1]).resolve()


def request(db, **kwargs):
    r = json.loads(
        subprocess.check_output(
            [worker, db], input=json.dumps(kwargs) + "\n", text=True
        )
    )
    if not r["ok"]:
        raise ValueError(r)
    return r


def case(db, treatment):
    lessons = [
        [{}, [2, c, 7], y] for c, y in zip(["lu", "vo", "mi"], [9, -5, 14], strict=True)
    ]
    queries = []
    for p in [True, False]:
        key = {"k": "p" if p else "q"}

        def choose(x, y):
            return x if p else y

        lessons.append([key, [3, "vo", 4, "lu", 5], choose(4, -6)])
        if treatment == "strict":
            lessons.append([key, [3, "mi", 4, "vo", 5], choose(7, -3)])
        else:
            labels = (-17, -5) if treatment.startswith("recorded") else (-5, -17)
            lessons.append([key, [3, "vo", 4, "mi", 5], choose(*labels)])
        if not treatment.endswith("2"):
            lessons.append(
                [key, [2, "vo", 5, "vo", 3], 0 if treatment == "strict" and p else -6]
            )
        queries.extend(
            [
                [key, [37, left, 41, right, 43]]
                for left, right in [("lu", "mi"), ("mi", "lu")]
            ]
        )
    fit = request(db, op="fit", observations=lessons)
    assert fit == request(db, op="read", pin=fit["pin"])
    assert fit["selected"] == [["k"]]
    cells = next(h["buckets"] for h in fit["hypotheses"] if h["selected"])
    r = request(db, op="predict", pin=fit["pin"], queries=queries)["rows"]
    if treatment.startswith("printed"):
        assert all(row["status"] == "ambiguous" and row["value"] is None for row in r)
    else:
        assert [row["root"] for row in r] == [2, 4, 4, 2]
        assert [row["value"] for row in r] == [1800, 1560, 3354, 3108]
        for row, q in zip(r, queries, strict=True):
            calls = {c["id"]: c for c in row["execution"]["calls"]}
            root = calls[row["root"]]
            child = calls[6 - row["root"]]
            use = next(i for i in root["inputs"] if i["source"] == child["id"])
            assert (
                use["result"] == child["result"]
                and use["provenance"] == child["provenance"]
            )
            blocked = request(
                db, op="withhold", pin=fit["pin"], query=q, use=use["use"]
            )
            assert blocked["rows"][0]["status"] == "missing"
        assert r == request(db, op="predict", pin=fit["pin"], queries=queries)["rows"]
    return dict(
        pin=fit["pin"],
        survivors=[len(c["survivors"]) for c in cells],
        status=[row["status"] for row in r],
        answers=[row["value"] for row in r],
    )


with tempfile.TemporaryDirectory() as tmp:
    results = {
        name: case(Path(tmp) / name, name)
        for name in ["printed2", "printed3", "recorded2", "recorded3", "strict"]
    }
    assert [r["survivors"] for r in results.values()] == [
        [51, 51],
        [32, 19],
        [24, 24],
        [12, 12],
        [7, 7],
    ]
    print(json.dumps(results, indent=2))
