"""Post-hoc recovery probe with no new lesson. Includes duty checks on the frozen invocations."""

from library import rpc
import json
import sys
from pathlib import Path
from itertools import product


def check(root):
    def get(n):
        return json.loads((root / (n + ".json")).read_text())

    reverse = get("reverse")
    primary = get("power")
    assert primary["lessons"] == reverse["lessons"]
    retry = rpc(
        root / "retry",
        op="study",
        query=dict(
            kind="joint",
            lessons=reverse["lessons"],
            last_equal=True,
            retry=True,
            commit=True,
        ),
    )
    assert all(retry[k] == v for k, v in reverse["steps"][0].items())
    assert len(retry["retry"]["trials"]) == 1
    trial = retry["retry"]["trials"][0]
    assert list(map(sum, zip(*trial["paired_grid_visits"]))) == [490, 490]
    assert all(
        r["after"][0] == r["larger_child_budget"][0] == pow(*r["point"])
        for r in retry["counterfactual"]
    )
    broken = [r for r in retry["counterfactual"] if r["before"][0] is None]
    assert broken[0]["failed"]["args"] == [2, 32]
    assert retry["pin"] == primary["steps"][-1]["pin"]
    assert retry["selection"] == primary["steps"][-1]["selection"]
    (root / "retry.json").write_text(json.dumps(retry, indent=2) + "\n")
    report = {}
    for name, f in [
        ("power", lambda x, y: x * y),
        ("squareplus", lambda x, y: x * x),
        ("squaretimes", lambda x, y: -x * y),
    ]:
        result = get(name)
        last = result["steps"][-1]
        pts = list(product(range(7, 23), repeat=2))
        child = rpc(root / name, op="read", pin=last["helper"], inputs=pts)
        assert all(v == f(*p) for p, (v, _) in zip(pts, child["answers"], strict=True))
        probes = [[2, n] for n in range(11)] + [
            [0, 0],
            [31, 3],
            [32, 3],
            [3, 4],
            [5, 6],
        ]
        req = dict(kind="audit", pin=last["pin"], inputs=probes)
        calls = rpc(root / name, op="study", query=req)
        assert calls == rpc(root / name, op="study", query=req)
        for row in calls["reports"]:
            for use in row["calls"]:
                assert use["entry"] == 1 and use["edge"] == 2 * use["node"] + 1
                if use["answer"] is not None:
                    assert f(*use["args"]) == use["answer"]
        report[name] = dict(child_matches=len(pts), audit=calls)
    reach = report["power"]["audit"]["reports"][:11]
    assert all(
        len(x["calls"]) == n and x["answer"] == 2**n for n, x in enumerate(reach)
    )
    assert report["squaretimes"]["audit"]["reports"][-2]["calls"][0]["answer"] == -9
    assert report["squaretimes"]["audit"]["reports"][-2]["calls"][1]["answer"] == 36
    # Offer the end-to-end acquired helper in a genuinely different search with no changes to its code.
    config = dict(
        op="fit",
        lessons=get("squaretimes")["lessons"],
        pool=list(product(range(7), repeat=2)),
        unit=True,
        both_seeds=True,
        cycles=True,
        size=3,
        fuel=96,
        commit=False,
    )
    denied = rpc(root / "power", **config)
    allowed = rpc(root / "power", parent=primary["steps"][-1]["helper"], **config)
    assert denied["signatures"] == 0 and allowed["signatures"] == 1
    assert rpc(root / "power", **config) == denied
    tests = list(product(range(7, 17), repeat=2))
    again = rpc(
        root / "power",
        op="study",
        query=dict(
            kind="reuse",
            pin=primary["steps"][-1]["helper"],
            examples=config["lessons"],
            inputs=tests,
        ),
    )["report"]
    assert again["program"] == allowed["program"] and again["stats"] == allowed["stats"]
    assert all(
        v == x * x * y for (v, _), (x, y) in zip(again["rows"], tests, strict=True)
    )
    report["reuse"] = dict(enabled=allowed, denied=denied, replayed=again)
    (root / "audit.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
