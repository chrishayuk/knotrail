"""Cross-programme synthetic controls. Every command opens its own process."""

from pathlib import Path
from subprocess import check_output
import json
import sys
from cases import BASE, cases, held, evaluate, request, development

binary = sys.argv[1]
work = Path(sys.argv[2]).resolve()


def report(db, name, d, episodes, goals, policy, prior, limit, seed):
    r = request(
        binary,
        db,
        op="fit",
        episodes=episodes,
        policy=policy,
        prior=prior,
        limit=limit,
        seed=seed,
    )
    duration = r.pop("us")
    pts = held(d)

    def read(pin):
        v = request(binary, db, op="read", pin=pin, inputs=pts)
        assert v == request(binary, db, op="read", pin=pin, inputs=pts)
        return v["rows"]

    old = read(r["before"])
    current = read(r["pin"])
    target = [evaluate(d, x, BASE) for x in pts]
    counts = dict(
        events=len(goals),
        accepted=0,
        first=0,
        complete=0,
        held=0,
        siblings=0,
        trials=0,
        slots=0,
        programs=0,
        work=r["work"],
        audit=r["audit"],
        filters=0,
        offline=0,
    )
    for episode, goal, o, c, decision in zip(
        episodes, goals, old, current, r["episodes"], strict=True
    ):
        assert o["answers"] == target
        if episode["shared"]:
            assert o["protected"] == c["protected"] == target
            counts["siblings"] += len(pts)
        else:
            assert o["protected"] is None and c["protected"] is None
        expected = [evaluate(d, x, goal) for x in pts]
        correct = sum(a == b for a, b in zip(c["answers"], expected, strict=True))
        counts["accepted"] += decision["selected"] is not None
        counts["first"] += int(
            bool(decision["trials"]) and decision["trials"][0]["pass"]
        )
        counts["complete"] += correct == len(pts)
        counts["held"] += correct
        counts["trials"] += len(decision["trials"])
        counts["slots"] += decision["slots"]
        counts["programs"] += decision["executed"]
        counts["filters"] += decision["filter_checks"]
        counts["offline"] += sum(v["visits"] for v in decision["diagnostics"])
        decision["held"] = correct
    Path(str(db) + ".json").write_text(json.dumps(r, indent=2))
    result = dict(
        **counts, before=r["before"], pin=r["pin"], held_cases=len(pts) * len(goals)
    )
    print(
        name,
        policy,
        limit,
        duration,
        "accepted",
        counts["accepted"],
        "complete",
        counts["complete"],
        "w",
        counts["work"],
        "first",
        counts["first"],
        "slots",
        counts["slots"],
        file=sys.stderr,
    )
    return result, r


summary = {}
source = work / "training"
lessons, source_goals = cases(198, "difference", 19, "teach")
summary["training"], raw = report(
    source, "train", "difference", lessons, source_goals, "teach", None, 5, 19
)
summary["library"] = raw["library"]
prior = dict(path=str(source), pin=raw["pin"])
rules = request(binary, source, op="audit", pin=prior["pin"])["rules"]
assert raw["library"]["atomic"] == 3 and raw["library"]["distinct"] == 4
assert len(rules) == 5
summary["rules"] = rules
tests = [
    ("arithmetic", "difference", "match", 1987),
    ("sets", "sets", "match", 2010),
    ("relations", "relations", "match", 1777),
    ("shift", "relations", "shift", 1777),
    ("compose", "sets", "compose", 2310),
]
for name, d, mode, seed in tests:
    episodes, goals = cases(seed, d, 18, mode)
    prior_results = {}
    arms = ["fresh", "fast", "random", "order", "apply"]
    if name in ("relations", "shift"):
        arms += ["frequency", "global"]
    if name == "compose":
        arms += ["atomic", "fused"]
    summary[name] = {}
    for arm in arms:
        for cap in [1, 5] if arm in ("apply", "fast", "order") else [5]:
            key = f"{arm}-{cap}"
            summary[name][key], prior_results[key] = report(
                work / f"{name}-{key}",
                name,
                d,
                episodes,
                goals,
                arm,
                None if arm in ("fast", "fresh", "random") else prior,
                cap,
                seed,
            )
    for cap in [1, 5]:
        a, b = [prior_results[f"{arm}-{cap}"] for arm in ("apply", "order")]
        assert a["pin"] == b["pin"] and a["work"] == b["work"]
        for left, right in zip(a["episodes"], b["episodes"], strict=True):
            assert right["executed"] == 0
            assert left["rank"] == right["rank"]
            assert [t["wiring"] for t in left["trials"]] == [
                t["wiring"] for t in right["trials"]
            ]
    if name == "compose":
        assert summary[name]["atomic-5"]["accepted"] == 0
        assert summary[name]["apply-5"]["pin"] == summary[name]["fused-5"]["pin"]
    if name in ("relations", "shift"):
        assert summary[name]["global-5"]["accepted"] == 9
assert request(binary, source, op="audit", pin=prior["pin"])["rules"] == rules
assert summary["shift"]["apply-1"]["accepted"] == 0
assert summary["relations"]["apply-1"]["accepted"] == 18


def raw_query(**kwargs):
    return json.loads(check_output([binary, source], input=json.dumps(kwargs).encode()))


chain = next(rule for rule in rules if rule["parents"])


def bind(refs, pin=prior["pin"]):
    return raw_query(op="bind", pin=pin, program=chain["program"], sources=refs)


assert not bind([99, 5])["ok"]
assert not bind([99, 5, 5])["ok"]
assert not bind([88, 3, 55], raw["changed"])["ok"]
summary["binding"] = bind([880021, 7, 200])
assert len(summary["binding"]["trace"]) == 2
assert bind([880021, 7, 200]) == summary["binding"]

# Distinct sources carrying equal observations can mask incompatible worlds.
for extra in [False, True]:
    cases2 = []
    goals2 = []
    for j in range(9):
        inputs = [(x, x, x + 1 + j) for x in range(1, 50)]
        if extra:
            inputs.append((1, 2, 4))
        for target in [(2, 1, 0), (2, 0, 1)]:
            labels = [evaluate("difference", p, target) for p in inputs]
            cases2.append(
                dict(
                    vocabulary="difference",
                    shared=True,
                    cue=1,
                    salt=42 + j,
                    inputs=inputs,
                    labels=labels,
                )
            )
            goals2.append(target)
    name = "challenge" if extra else "alias"
    summary[name] = {}
    for arm in ("apply", "guard"):
        row, response = report(
            work / f"{name}-{arm}",
            name,
            "difference",
            cases2,
            goals2,
            arm,
            prior,
            5,
            99,
        )
        summary[name][arm] = row
        if not extra:
            assert all(
                a | {"held": 0} == b | {"held": 0}
                for a, b in zip(response["episodes"][::2], response["episodes"][1::2])
            )
assert summary["alias"]["apply"]["complete"] == 9
assert summary["alias"]["guard"]["accepted"] == 0
assert summary["challenge"]["guard"]["complete"] == 18
assert summary["compose"]["apply-5"]["slots"] > summary["compose"]["fused-5"]["slots"]
# Reorder a fixed library without touching observations or labels.
randomized = []
episodes, goals = cases(1777, "relations", 18, "match")
for seed in (67, 421, 750, 882, 1608, 4612, 12005, 85001):
    out, _ = report(
        work / f"permutation-{seed}",
        "random-rotation",
        "relations",
        episodes,
        goals,
        "random",
        None,
        5,
        seed,
    )
    randomized.append(
        dict(seed=seed, first=out["first"], work=out["work"], complete=out["complete"])
    )
summary["order_sensitivity"] = randomized
# Repeat composition without the one singleton rotation in the source.
subset, subraw = report(
    work / "transpositions",
    "subset",
    "difference",
    lessons[:-1],
    source_goals[:-1],
    "teach",
    None,
    5,
    0,
)
assert subraw["library"]["distinct"] == 3
assert subraw["library"]["programs"] == raw["library"]["programs"]
unseen, goals = cases(2310, "sets", 18, "compose")
control, _ = report(
    work / "unseen",
    "unseen",
    "sets",
    unseen,
    goals,
    "apply",
    dict(path=str(work / "transpositions"), pin=subset["pin"]),
    5,
    2310,
)
assert control == summary["compose"]["apply-5"]
summary["transpositions_only"] = subset
summary["unseen"] = control
development(binary, work)
print(json.dumps(summary, indent=2, sort_keys=True))
