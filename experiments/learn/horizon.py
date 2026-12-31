"""Summarise frozen study receipts and build an offline replay, without refitting."""

import hashlib
import json
from pathlib import Path

ARMS = ("empty", "inherited", "shuffled", "unrelated", "exhaustive", "recent")
FORKS = ("full", "recent", "sampled", "fresh")
OUT = Path("target")


def receipt(name, digest):
    raw = (OUT / (name + ".json")).read_bytes()
    if hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError(f"{name} changed. Review raw evidence before updating pins.")
    return json.loads(raw)


def autonomous(histories):
    summary = {}
    for name in ARMS:
        runs = [next(a for a in h["arms"] if a["arm"] == name) for h in histories]
        steps = [s for a in runs for s in a["steps"]]
        exact = [s["stage"] for s in steps if s["search"]["held_exact"]]
        summary[name] = {
            "acquired_exact": len(exact),
            "repeat_exact": sum(i % 10 == 0 for i in exact),
            "active_exact": sum(s["active_hits"] == 16 for s in steps),
            "blocks": [sum((i - 1) // 10 == j for i in exact) for j in range(10)],
            **{
                k: sum(s["search"]["trials"][k] for s in steps)
                for k in ("candidates", "teacher_queries", "priority_source_checks")
            },
            **{
                k: sum(a[k] for a in runs)
                for k in (
                    "previous_exact_before",
                    "previous_exact_after",
                    "keyed_exact",
                    "shared_exact",
                )
            },
        }
    return summary


def paired(rows):
    result = {"attempts": len(rows)}
    for arm in FORKS:
        pairs = [(r["full"]["held_exact"], r[arm]["held_exact"]) for r in rows]
        result[arm] = {
            "exact": sum(b for a, b in pairs),
            "gained": pairs.count((False, True)),
            "lost": pairs.count((True, False)),
        }
    return result


def controls(histories, study, index, arms):
    counts = {}
    for h in histories:
        for r in h["controls"][study]:
            cell = counts.setdefault(r[index], dict.fromkeys(arms, 0))
            for name in arms:
                cell[name] += (
                    r[name] == 16 if name == "direct_hits" else r[name]["held_exact"]
                )
    return counts


def frame(s):
    a = s["search"]
    t = a["trials"]
    return [
        s["eligible"],
        t["candidates"],
        t["priority_source_checks"],
        a["held_exact"],
        a["acquired"],
        a["source"],
        s["active_hits"],
    ]


def main():
    first = receipt(
        "horizon", "f7cd36a0a9fc890768ab8df540a2c58322bf11721daf3cac6f5a913232017a64"
    )
    second = receipt(
        "confirm", "0d5347683fe2b624ee78a866c78954dac03f4feca95ad07345ecd210c589e236"
    )
    receipt(
        "selective", "82765504c03fe47fd8bdd7902815e60fbc4e8bf981609370822c78544a7d9bae"
    )
    histories = first["histories"] + second["histories"]
    rows = [r for f in second["forks"] for r in f["cases"]]
    late = [r for r in rows if r["stage"] > 90]
    blocked = [r for r in late if r["distinct_prior"] >= 48 and not r["seen"]]
    report = {
        "initial": autonomous(first["histories"]),
        "confirmation": autonomous(second["histories"]),
        "paired": paired(rows),
        "last_ten": paired(late),
        "saturated": paired(blocked),
        "misleading": controls(histories, "misleading", "misleading", ["search"]),
        "changed": controls(
            histories, "changed", "changed", ["inherited", "empty", "exhaustive"]
        ),
        "delayed": controls(
            histories,
            "delayed",
            "gap",
            ["full", "recent", "promoted", "empty", "direct_hits"],
        ),
        "control_setup_candidates": sum(
            a["trials"]["candidates"] for h in histories for a in h["controls"]["setup"]
        ),
    }
    print(json.dumps(report, indent=2))
    replay = {
        h["seed"]: [
            h["goals"],
            {a["arm"]: [frame(s) for s in a["steps"]] for a in h["arms"]},
        ]
        for h in histories
    }
    html = Path("race.html").read_text()
    (OUT / "race.html").write_text(
        html.replace("__HISTORIES__", json.dumps(replay, separators=(",", ":")))
    )


if __name__ == "__main__":
    main()
