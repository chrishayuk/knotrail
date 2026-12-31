"""Replay fixed grants and audit their calibration. No grant is fit to its evaluation labels."""

import json
import os
import gzip
import sys
import subprocess
import tempfile
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean
import math

sys.path.insert(0, str(Path("../invent").resolve()))
from authority import assess


def load(f):
    with gzip.open(f, "rt") as file:
        return list(map(json.loads, file))


def audit(root, name, train, inputs):
    # Cold replies attest to fit and frozen grants. No evaluation labels here.
    r = assess(root / name, train, inputs, "context")
    assert len(r["selected"]) == 1
    keys = r["selected"][0]

    def cell(row):
        return (
            row["arm"],
            row["pin"],
            row["permission"],
            tuple(row["attrs"][i] for i in keys),
        )

    support = defaultdict(lambda: defaultdict(list))
    for a in train:
        support[cell(a)][a["group"]].append(a["gain"])
    queries = {(x["event"], x["offer"]): x for x in inputs}
    submitted = []
    for row in r["events"]:
        assert not row["group_overlap"]
        if row["choice"] is None:
            continue
        q = queries[row["event"], row["choice"]]
        [v] = row["votes"]
        [o] = [o for o in v["offers"] if o["offer"] == row["choice"]]
        groups = [[len(a), sum(a)] for a in support[cell(q)].values()]
        assert sum(x[0] for x in groups) == o["estimate"][1]
        submitted.append(
            dict(
                event=row["event"],
                offer=row["choice"],
                expected=o["estimate"][0],
                groups=groups,
            )
        )
    receipt = json.loads(
        subprocess.check_output(
            [Path(os.environ["BIN"]) / "credit"],
            input=json.dumps(submitted) + "\n",
            text=True,
        )
    )
    assert receipt["ok"]
    grants = receipt["grants"]
    return dict(pin=r["pin"], keys=keys, n=len(r["events"]), grants=grants)


def score(grants, labels):
    total = sum(r["estimated"] for r in grants)
    result = dict(
        issued=len(grants),
        predicted=round(total, 6),
        cells_by_group_count=Counter(r["origins"] for r in grants),
    )
    if labels is not None:
        actual = [labels[r["event"], r["offer"]] for r in grants]
        result.update(
            realized=sum(actual),
            lost=sum(x < 0 for x in actual),
            gained=sum(x > 0 for x in actual),
        )
    return result


def report(run, labels=None):
    grants = run["grants"]
    result = dict(
        pin=run["pin"],
        opportunities=run["n"],
        keys=run["keys"],
        original=score(grants, labels),
    )
    for k in ("guard", "stable"):
        alt = [r for r in grants if r[k]]
        best = [r for r in grants if r["rank"] < len(alt)]
        result[k] = dict(screen=score(alt, labels), highest=score(best, labels))
        if labels and grants:
            # Exact moments of a uniform subset without replacement, same number of grants.
            ys = [labels[r["event"], r["offer"]] for r in grants]
            avg = mean(ys)
            n = len(ys)
            m = len(alt)
            result[k].update(
                random_mean=m * avg,
                random_sd=math.sqrt(
                    m * (n - m) / max(1, n - 1) * mean((y - avg) ** 2 for y in ys)
                ),
            )
    return result


def foundation(root):
    aggregate = json.loads(Path("fixtures/aggregate.json").read_text())
    result = {}
    for name in ["rank", "stage"]:
        train, test = load(f"fixtures/{name}-context.jsonl.gz")
        run = audit(root, name, train["rows"], test["rows"])
        r = report(run)
        a = aggregate[name]
        assert abs(r["original"]["predicted"] - a["expected"]) < 1e-5
        assert r["original"]["issued"] == sum(a["arms"].values())
        r["original"].update(
            realized=a["realized"],
            estimated_minus_realized=a["expected"] - a["realized"],
        )
        result[name] = r
    return result


def lexical(root):
    train, test, scored = [
        load(f"../invent/fixtures/{k}.jsonl.gz") for k in ("fit", "predict", "check")
    ]
    r = audit(root, "lex", train, test)
    labels = {(o["event"], o["offer"]): o["gain"] for o in scored}
    return report(r, labels)


def zero():
    # Zero producer-supplied development only. Keep identical net and opposite individual reversals.
    panel = [
        (-1, -1, -1, 11),
        (1, 1, 1, 9),
        (1, -1, -1, 4),
        (-1, 1, 1, 2),
        (0, -1, -1, 1),
        (-1, -1, 1, 1),
        (1, 1, -1, 1),
    ]
    x = [(a, b, c) for a, b, c, n in panel for _ in range(n)]
    assert len(x) == len(
        json.loads(Path("../invent/fixtures/distinction.json").read_text())["records"]
    )

    def paired(i, j):
        delta = [(row[j] - row[i]) / 2 for row in x]
        return dict(
            net=sum(delta),
            improved=sum(y > 0 for y in delta),
            worse=sum(y < 0 for y in delta),
            ties=delta.count(0),
        )

    return dict(
        n=len(x), once=paired(0, 1), repeat=paired(0, 2), repeat_vs_once=paired(1, 2)
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        print(
            json.dumps(
                dict(foundation=foundation(root), lexical=lexical(root), zero=zero()),
                indent=2,
            )
        )
