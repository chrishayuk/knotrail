"""Cross-check Zero's public development material, plus synthetic stopping and change."""

from authority import smoke, assess
from chain import call
from pathlib import Path
from itertools import product
import tempfile
import json
import random
from collections import Counter


def zero(root):
    first = json.loads(Path("fixtures/development.json").read_text())["development"]
    second = json.loads(Path("fixtures/distinction.json").read_text())
    checks = []
    for n, (fit, predict) in enumerate(
        [
            (first["fit"], first["predict"]),
            (second["fit_request"], second["predict_request"]),
        ]
    ):
        db = root / f"z{n}"
        r = call(db, exe="learn-context", **fit)
        assert predict["pin"] == r["pin"]
        predictions = call(db, exe="learn-context", **predict)
        checks.append(
            dict(
                pin=r["pin"],
                selected=r["selected"],
                statuses=[q["status"] for q in predictions["rows"]],
                values=[q["value"] for q in predictions["rows"]],
            )
        )
    assert checks[0]["statuses"] == ["inconsistent"]
    assert checks[1]["selected"] == [["s"]] and checks[1]["values"] == [16, 13]
    # Retrospective direct opening holdout, including ties. Frozen distance split was chosen with hindsight.
    train = []
    for i, (opening, seat, _, attrs, v, w) in enumerate(second["records"]):
        train.append(
            dict(
                group=str(opening),
                event=str(i),
                offer="apply",
                base=0,
                arm="apply",
                pin="fit5",
                permission="once",
                attrs=[int(attrs[-1] <= 250000)],
                gain=(w - v) / 2,
            )
        )
    test = [{k: v for k, v in row.items() if k != "gain"} for row in train]
    modes = {}
    for mode in ["pooled", "context"]:
        r = assess(root / f"zg{mode}", train, test, mode)
        modes[mode] = dict(selected=r["selected"], direct_folds=r["scores"])
    return dict(
        replays=checks, neutral=sum(x["gain"] == 0 for x in train), grouped=modes
    )


def detect(root):
    # Same recorded discrepancy. Competing causes are transient, changed, or unobservable.
    rows = [[1, 0, 0], [1, 1, 1]]
    stats = Counter()
    for allow in (True, False):
        for seed, kind in product(range(12), range(2)):
            db = root / str((allow, seed, kind))
            price = random.Random(seed).randint(1, 4)
            panel = dict(
                rows=rows,
                costs=[1, price if allow else 0, 0],
                budget=4,
                observations=[[0, 1]],
            )
            start = call(db, "fit", exe="investigate", panel=panel)
            if not allow:
                assert (
                    start["stop"] == "no_distinguishing_probe"
                    and start["agreement"][2] is None
                )
                stats["abstain"] += 1
            else:
                assert start["next"] == 1
                out = call(
                    db,
                    "append",
                    exe="investigate",
                    pin=start["pin"],
                    observation=[1, kind],
                )
                stats["right"] += int(out["agreement"][2] == kind)
    return stats


def stopping(root):
    # Choose investigation permission. X is informative, Y is correlated only in training.
    def episodes(offset, training):
        cases = []
        for i in range(offset, offset + 96):
            useful = i % 2
            # benefit 1 if discrepancy discovered, pay .25 even for unhelpful checks
            payoff = int(i % 8 != 1 and useful) - 0.25
            cases.append(
                dict(
                    group=f"g{i}",
                    event=f"q{i}",
                    offer="probe",
                    pin="p",
                    permission="one",
                    arm="probe",
                    base=0.5,
                    attrs=[useful, useful if training and i % 7 else 1 - useful],
                    gain=payoff,
                )
            )
        return cases

    train = episodes(0, True)
    cases = episodes(96, False)
    test = [{k: v for k, v in c.items() if k != "gain"} for c in cases]
    out = {}
    for mode in ["pooled", "context"]:
        r = assess(root / mode, train, test, mode)
        assert not any(e["group_overlap"] for e in r["events"])
        chosen = [
            c["gain"] for c, e in zip(cases, r["events"], strict=True) if e["choice"]
        ]
        out[mode] = dict(net=sum(chosen), queries=len(chosen), keys=r["selected"])
    out["random_net"] = sum(c["gain"] for c in random.Random(198).sample(cases, 48))
    out["fixed_field_net"] = max(
        sum(c["gain"] for c in cases if c["attrs"][j] == v)
        for j, v in product(range(2), repeat=2)
    )
    out["oracle"] = sum(max(0, c["gain"]) for c in cases)
    return out


with tempfile.TemporaryDirectory() as td:
    root = Path(td)
    print(
        json.dumps(
            dict(
                zero=zero(root),
                change=detect(root),
                stop=stopping(root),
                authority=smoke(root),
            ),
            indent=2,
        )
    )
