"""Summarise the deterministic BENCH-023–026 and 028 rows on stdin."""

import hashlib
import json
import sys
from collections import Counter
from pathlib import Path


def paired(base, other):
    counts = Counter(zip(base, other, strict=True))
    return {"gained": counts["0", "1"], "lost": counts["1", "0"]}


def summary(histories):
    groups = {}
    scores = {}
    for group in zip(*(h["arms"] for h in histories), strict=True):
        name = group[0]["strategy"]
        if any(arm["strategy"] != name for arm in group):
            raise ValueError("strategy order changed")
        rows = [arm["totals"] for arm in group]
        scores[name] = "".join(arm["successes"] for arm in group)
        total = {
            k: sum(r[k] for r in rows)
            for k in rows[0]
            if k not in ("context_work", "blocks")
        }
        total["blocks"] = [
            sum(block) for block in zip(*(r["blocks"] for r in rows), strict=True)
        ]
        total["context_primitives"] = sum(r["context_work"]["primitives"] for r in rows)
        if (
            total["exact"] != scores[name].count("1")
            or total["exact"] != sum(total["blocks"])
            or total["novel_exact"] + total["repeat_exact"] != total["exact"]
        ):
            raise ValueError("incorrect acquisition totals")
        groups[name] = total
    for name in groups:
        groups[name]["vs_recent16"] = paired(scores["Window(16)"], scores[name])
    return groups


def main():
    raw = sys.stdin.buffer.read()
    sha = hashlib.sha256(raw).hexdigest()
    if sha != "6921ebe12887e9f1aad5cc0f9983e343ad7fc01f7dbb178933e2c4e813228c32":
        raise ValueError(f"Inspect changed promotion evidence {sha}")
    histories = json.loads(raw)["histories"]
    report = {
        "sha256": sha,
        "hundred": summary(histories[:16]),
        "thousand": summary(histories[16:]),
    }
    baseline = json.loads(Path("reports/extended/horizon.json").read_text())[
        "confirmation"
    ]
    for arm, prior in [
        ("Window(0)", "empty"),
        ("Window(16)", "recent"),
        ("Full", "inherited"),
        ("Exhaustive", "exhaustive"),
    ]:
        old = baseline[prior]
        row = report["hundred"][arm]
        for k, j in [
            ("candidates", "trials"),
            ("acquired_exact", "exact"),
            ("teacher_queries", "teacher_queries"),
            ("blocks", "blocks"),
            ("keyed_exact", "keyed_exact"),
        ]:
            if row[j] != old[k]:
                raise ValueError((arm, k))
    report["recovery_setup_trials"] = sum(
        h["recovery"]["setup_trials"] for h in histories
    )
    recovery = {}
    for group in zip(*(h["recovery"]["probes"] for h in histories), strict=True):
        cell = recovery.setdefault(group[0]["gap"], {})
        cell[group[0]["strategy"]] = {
            key: sum(r[key] for r in group)
            for key in (
                "exact",
                "old_eligible",
                "old_parent",
                "trials",
                "context_primitives",
            )
        }
    report["recovery"] = recovery
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
