"""Read-only intake of already released or unsealed research evidence.

Use explicit sibling repositories only. Neither training nor evaluation of consumer
models is run here. The checks use the producers' records, never inferred labels.
"""

import argparse
import csv
import gzip
import hashlib
import io
import json
import math
import statistics as stats
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    "root", type=Path, help="Parent of the independent research checkouts"
)
parser.add_argument(
    "--pairs",
    type=Path,
    help="Optional de-identified scores for the public Learn comparison",
)
args = parser.parse_args()
base = args.root
digests = {}
scoring = {}


def raw(name):
    data = (base / name).read_bytes()
    digests[name] = hashlib.sha256(data).hexdigest()
    return gzip.decompress(data) if name.endswith(".gz") else data


def read(name):
    return json.loads(raw(name))


def archive(name):
    path = "organise/qualify/results/" + name + ".jsonl"
    return map(
        json.loads, raw(path + ("" if name == "discover" else ".gz")).splitlines()
    )


def require(p, why):
    if not p:
        raise ValueError(why)


def paired(items):
    pairs = list(items)
    deltas = [a - b for a, b in pairs]
    return dict(
        n=len(pairs),
        once=sum(a for a, _ in pairs),
        repeated=sum(b for _, b in pairs),
        improved=sum(x > 0 for x in deltas),
        degraded=sum(x < 0 for x in deltas),
        equal=deltas.count(0),
        gross_gain=sum(max(0, d) for d in deltas),
        gross_loss=sum(max(0, -d) for d in deltas),
    )


def zero():
    prefix = "knotrail-zero/work/foundation-learn/foundation/"
    result = {}
    for label, start in [("once", 0), ("validation", 6)]:
        openings = []
        games = []
        seen = set()
        for j in [0, 1]:
            panel = read(prefix + f"consequences/results/{label}{j}.gz")
            require(
                len(panel["roots"]) == 64 and len(panel["games"]) == 6, "opening panel"
            )
            for i, root in enumerate(panel["roots"]):
                root = tuple(root)
                require(root not in seen, "repeated opening")
                seen.add(root)
                local = []
                for h in range(start, start + 6):
                    seats = panel["games"][str(h)][i]
                    require(len(seats) == 2, "colour pairing")
                    for seat, (a, b) in enumerate(seats):
                        require(a[2] == min(1, b[2]), "permission")
                        if b[2] < 2:
                            require(a == b, "changed without repeat")
                        require(a[1] in [-1, 0, 1] and b[1] in [-1, 0, 1], "outcome")
                        local.append(((1 + a[1]) / 2, (1 + b[1]) / 2))
                        scoring.setdefault("zero/" + label, []).append(
                            [f"{j}/{i}/{h}/{seat}", local[-1][1], local[-1][0]]
                        )
                games.extend(local)
                openings.append(stats.mean(x - y for x, y in local) * 100)
        diff = stats.mean(openings)
        radius = 1.96 * stats.stdev(openings) / math.sqrt(len(openings))
        result[label] = dict(
            paired(games),
            openings=len(seen),
            difference_pp=round(diff, 2),
            interval=[round(diff - radius, 2), round(diff + radius, 2)],
        )
    require(result["validation"]["interval"] == [-0.98, 7.94], "replication interval")
    series = read(prefix + "coexist/results/replication.json")["prefix"]["8"]
    require(
        all(
            r["losses"] == 0
            and r["wins"]
            == series[0]["wins"] + sum(x["gains"] for x in series[: i + 1])
            for i, r in enumerate(series)
        ),
        "coexist",
    )
    result["frozen_path_prefix_8"] = [series[0]["wins"], series[-1]["wins"]]
    return result


def qlm():
    data = read("qlm/qualify/continuation-permissions-20261231/qlm.json")
    pairs = defaultdict(list)
    for line, arms in enumerate(data["rows"].values()):
        require(
            arms["restored"] == arms["repeated"]
            and arms["once"][0] == arms["repeated"][0],
            "restore or first draw",
        )
        for position, (a, b) in enumerate(
            zip(arms["once"], arms["repeated"], strict=True)
        ):
            require(a["target"] == b["target"], "target mismatch")
            for mode in ("actual", "teacher"):
                pairs[mode].append(
                    (int(a[mode][1] == a["target"]), int(b[mode][1] == b["target"]))
                )
                scoring.setdefault("qlm/" + mode, []).append(
                    [f"{line}/{position}", pairs[mode][-1][1], pairs[mode][-1][0]]
                )
    return dict(
        lines=len(data["rows"]),
        worker=data["worker"],
        pins=data["pins"],
        **{k: paired(v) for k, v in pairs.items()},
    )


def organise():
    discovery = defaultdict(list)
    for r in archive("discover"):
        if r["case"] == "replicate":
            discovery[r["policy"]].append(r["audit"]["errors"] == 0)
    twins = defaultdict(list)
    for r in archive("identity/twins"):
        twins[r["seed"]].append(r)
    identical = sum(
        len(v) == 3
        and len({str(x["texts"]) for x in v}) == 1
        and len({x["evaluation"] for x in v}) == 3
        for v in twins.values()
    )
    residual = {}
    nested = list(archive("residual/paired"))
    for family in ["nested", "shared"]:
        sample = [r for r in nested if r["family"] == family]
        require(
            len(sample) == len({r["seed"] for r in sample}) == 80, "residual worlds"
        )
        labels = ["joint_strict", "regroup_all", "regroup_positive"]
        results = [[int(r["scores"][k][0] == 0) for r in sample] for k in labels]
        for n in [0, 1]:
            scoring[f"organise/{family}/{labels[n + 1]}"] = [
                [str(r["seed"]), x, y]
                for r, x, y in zip(sample, results[n], results[n + 1], strict=True)
            ]
        residual[family] = dict(
            exact=list(map(sum, results)),
            paired_transitions=[
                dict(Counter(f"{a}>{b}" for a, b in zip(first, second, strict=True)))
                for first, second in zip(results, results[1:])
            ],
        )
    require(residual["nested"]["exact"] == [19, 62, 78], "misassigned evidence")
    designs = next(archive("connect/separation"))["designs"]
    connect = {
        r["length"]: r["resolved"]
        for r in designs
        if not r["bundled"] and r["pairs"] == 1000
    }
    preserve = defaultdict(list)
    for r in archive("preserve/audit"):
        if r["seed"] >= 8:
            preserve[r["policy"]].append(r)
    for batch in preserve.values():
        require(len(batch) == 32, "challenge repeats")
    cold = Counter()
    for r in archive("challenge"):
        if r["case"] != "low":
            continue
        a, b, h = r["methods"]["Cover"]
        group = "saw" if any(a["first"] + b["first"]) else "missed"
        cold[group + "_held"] += len(h["first"])
        cold[group + "_found"] += sum(t > 0 for t in h["first"])
    retained = [
        r["stats"]
        for r in archive("archive/retention")
        if r["budget"] == 5 and r.get("permission", 0) > 0
    ]
    require(len(retained) == 127, "must exclude unchanged contract")
    return dict(
        discovery={k: [sum(v), len(v)] for k, v in discovery.items()},
        identical_text_triples=identical,
        residual=residual,
        connect=connect,
        preserve={
            k: dict(
                exact=sum(not r["bad"] for r in v),
                replies=sum(r["outputs"] for r in v),
                inputs=sum(r["inputs"] for r in v),
            )
            for k, v in preserve.items()
        },
        challenge=cold,
        archive_pct={
            k: round(100 * sum(r[k]["safe"] for r in retained) / (127 * 2048), 2)
            for k in retained[0]
        },
    )


def maths():
    p = "qlm-maths/MATH-FOUNDATION-021/"
    scores = read(p + "precedence-results.json")
    enumeration = defaultdict(list)
    for row in csv.DictReader(
        raw(p + "candidates.tsv").decode().splitlines(), delimiter="\t"
    ):
        ranks = list(map(int, [row[k] for k in ["A", "S", "swappedS", "M"]]))

        def left(i, j):
            return ranks[i] > ranks[j] or (
                ranks[i] == ranks[j] and row["tie"] == "left"
            )

        for name, i, j in [("AM", 0, 3), ("MA", 3, 0)]:
            require(row[name] == ("L" if left(i, j) else "R"), "grouping direction")
        enumeration[row["treatment"] + "/" + row["context"]].append(
            (row["AM"], row["MA"])
        )
    for suffix in ("P", "Q"):
        out = enumeration["recorded2/" + suffix]
        require(
            len(out) == 24
            and len(set(out)) == 1
            and len(set(enumeration["printed2/" + suffix])) > 1,
            "indirect precedence",
        )
    for name in ["candidates.tsv", "precedence-results.json", "CORRECTION-MATH-019.md"]:
        raw(p + name)
    for line in raw(p + "audit.sha256").decode().splitlines():
        sha, name = line.split()
        require(digests[p + name] == sha, "Maths addendum identity")
    derive = "knotrail-learn-qualification/LEARN-DERIVE-001-MATH-017/"
    trial = read(derive + "result.json")
    require(trial == read(derive + "replay.json"), "DERIVE replay")
    with zipfile.ZipFile(
        io.BytesIO(raw("qlm-maths/MATH-FOUNDATION-011-015/MATH-012-FOLD.zip"))
    ) as data:
        fold = json.loads(data.read("fold/results.json"))
    return dict(
        derive=trial["totals"],
        fold={
            k: [fold[k + "/passed"], fold[k + "/total"]]
            for k in [
                "distinct-draw",
                "inner-switch",
                "outer-switch",
                "bypass",
                "unknown-receipt",
                "unknown-draw",
            ]
        },
        priority=scores,
        grouping={k: [len(v), len(set(v))] for k, v in enumeration.items()},
    )


def intake():
    ex = read("knotrail-learn-qualification/LEARN-EXPRESS-001/receipt.json")
    trust = "gpt2-extract-001/general/opportunity/results/"
    ref = read(trust + "qualification.json")
    return dict(
        maths=maths(),
        organise=organise(),
        zero=zero(),
        qlm=qlm(),
        express=ex,
        trust=dict(
            stale=ref["rows"]["stale"]["bits"],
            refit=ref["refit_vs_stale"],
            matched=read(trust + "controls.json")["matched"],
        ),
    )


if __name__ == "__main__":
    evidence = intake()
    data = json.dumps(scoring, sort_keys=True, separators=(",", ":")).encode() + b"\n"
    if args.pairs:
        args.pairs.write_bytes(data)
    print(
        json.dumps(
            dict(
                evidence=evidence,
                sha256=digests,
                pairs_sha256=hashlib.sha256(data).hexdigest(),
            ),
            indent=2,
            sort_keys=True,
        )
    )
