"""Exercise only the worker protocol. Every invocation is a fresh process."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

EXE = Path(sys.argv[1]).resolve()
NODES = [
    {"id": i, "value": n} for i, n in enumerate((2, 3, 1, 4, 5, 2, 3, 1, 1, 4), 1)
] + [
    {"id": i, "op": op, "inputs": [a, b]}
    for i, op, a, b in [
        (11, "add", 1, 2),
        (12, "add", 3, 4),
        (13, "add", 11, 6),
        (14, "mul", 11, 7),
        (15, "sub", 12, 8),
    ]
]


def invoke(db, ok=True, **req):
    data = subprocess.check_output([EXE, db], input=json.dumps(req) + "\n", text=True)
    response = json.loads(data)
    assert response["ok"] == ok, (req, response)
    if ok:
        seen = {}
        for call in response["calls"]:
            assert call["id"] not in seen
            for index, use in enumerate(call["inputs"]):
                assert use["slot"] == index
                if use["enabled"]:
                    src = seen[use["source"]]
                    for k in ("provenance", "result", "value"):
                        assert use[k] == src[k]
                else:
                    assert all(
                        use[k] is None for k in ("provenance", "result", "value")
                    )
            seen[call["id"]] = call
    return response


def comparable(r):
    return [
        (
            c["id"],
            c["status"],
            c["cause"],
            c["provenance"],
            c["content"],
            c["value"],
            [{k: v for k, v in u.items() if k != "result"} for u in c["inputs"]],
        )
        for c in r["calls"]
    ]


def test(db):
    create = dict(op="create", nodes=NODES)
    start = invoke(db, **create)
    invoke(db, False, **create)
    assert start == invoke(db, op="read", pin=start["pin"])
    base = {c["id"]: c for c in start["calls"]}
    assert len({base[i]["result"] for i in (5, 11, 12)}) == 3
    assert len({base[i]["content"] for i in (5, 11, 12)}) == 1
    assert len({base[i]["provenance"] for i in (5, 11, 12)}) == 3
    current = start
    reports = [start]
    rewire = [{"use": 22, "source": 9}, {"use": 23, "source": 10}]
    for changes, expected, reran in [
        ([{"literal": 2, "value": 4}], [6, 5, 5, 8, 18, 4], [2, 11, 13, 14]),
        (rewire, [5, 5, 5, 7, 15, 4], [11, 13, 14]),
        ([{"use": 26, "enabled": False}], [5, 5, 5, None, 15, 4], [13]),
        (
            [{"producer": 11, "enabled": False}],
            [None, 5, 5, None, None, 4],
            [11, 13, 14],
        ),
        ([{"literal": 5, "value": 8}], [5, 5, 8, 7, 15, 4], [5]),
        ([{"literal": 3, "value": 4}], [5, 8, 5, 7, 15, 7], [3, 12, 15]),
        (
            [{"use": 22, "source": 2}, {"use": 23, "source": 1}],
            [5, 5, 5, 7, 15, 4],
            [11, 13, 14],
        ),
        (
            [{"use": 30, "source": 8}, {"use": 31, "source": 12}],
            [5, 5, 5, 7, 15, -4],
            [15],
        ),
    ]:
        edited = invoke(db, op="edit", pin=current["pin"], changes=changes)
        calls = {c["id"]: c for c in edited["calls"]}
        assert [calls[i]["value"] for i in (11, 12, 5, 13, 14, 15)] == expected
        assert [
            r["id"] for r in edited["revision_trace"]["events"] if r["outcome"] == "ran"
        ] == reran, edited["revision_trace"]
        assert [
            i for i in sorted(base) if base[i]["provenance"] != calls[i]["provenance"]
        ] == reran
        invoke(db, False, op="edit", pin=current["pin"], changes=changes)
        assert edited == invoke(db, op="read", pin=edited["pin"])
        reports.append(edited)
        if expected[0] == 6:
            edited = invoke(db, op="edit", pin=edited["pin"], changes=rewire)
            assert edited == invoke(db, op="read", pin=edited["pin"])
            assert [
                r["id"]
                for r in edited["revision_trace"]["events"]
                if r["outcome"] == "ran"
            ] == [11, 13, 14]
            reports.append(edited)
        current = invoke(db, op="restore", pin=edited["pin"], **{"from": start["pin"]})
        assert current["state"] == start["state"] and current["pin"] != start["pin"]
        assert comparable(current) == comparable(start)
        assert current == invoke(db, op="read", pin=current["pin"])
        reports.append(current)
    for changes in [
        [{"literal": 1, "value": 2**63 - 1}],
        [{"use": 22, "source": 11}],
        [{"use": 26, "source": 77}],
        [{"literal": 1, "value": 4}] * 2,
    ]:
        invoke(db, False, op="edit", pin=current["pin"], changes=changes)
    invoke(db, False, op="read", pin="0" * 64)
    assert invoke(db, op="read", pin=start["pin"]) == start
    assert invoke(
        db, op="edit", pin=current["pin"], changes=[{"literal": 1, "value": 1}]
    )["ok"]
    return reports


with tempfile.TemporaryDirectory() as tmp:
    reports = test(Path(tmp) / "one")
    assert reports == test(Path(tmp) / "two")
    print(json.dumps(reports, sort_keys=True))
