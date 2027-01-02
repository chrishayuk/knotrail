"""Use the frozen INVENT-010 executable as a synthetic observation and deployment environment."""

from pathlib import Path
import json, sys, tempfile, random
from collections import Counter
from study import build
from smoke import call

binary, archive = sys.argv[1:]
archive = Path(archive).resolve()
sys.path.insert(0, str(archive / "research/experiments/learn/invent010"))
from worlds import world

worker = archive / "bin/dynamic"


def stage(tag, panel, policy, prior=None):
    db = base / tag
    tasks, labels = zip(*panel)
    (data,) = call(
        worker,
        db,
        [dict(op="fit", cases=tasks, policy=policy, prior=prior, seed=717171)],
    )
    assert data["ok"], str(data)[:200]
    pin = data["pin"]
    (check,) = call(
        worker, db, [dict(op="read", pin=pin, points=[h["held"] for h in labels])]
    )
    assert check["ok"]
    for h, row, r in zip(labels, check["rows"], data["records"], strict=True):
        assert row["protected"] == h["before"]
        if r["accepted"]:
            assert (
                row["active"] == h["expected"] and sorted(r["actions"]) == h["wiring"]
            )
        else:
            assert row["active"] == h["before"]
    pins[tag] = pin
    costs[tag] = data["cost"]
    return [r["accepted"] for r in data["records"]], pin


def examine(name, domain, group, seed):
    rows = group["rows"]

    def task(i, role):
        return world(
            seed + 3 * i + role,
            domain,
            "both" if rows[i][["first", "second", "target"][role]] == 1 else "shift",
            24 + i % 8,
        )

    def replay(tag, ix, role, policy):
        if not ix:
            return [], 0
        key = name + "-" + tag
        accepted, pin = stage(
            key,
            [task(i, role) for i in ix],
            policy,
            None if policy == "compact" else prior,
        )
        c = costs[key]
        return accepted, c["site_calls"] + c["projection_calls"]

    all_ids = list(range(len(rows)))
    first, free = replay("primary", all_ids, 0, "execute")
    quote = []
    for j, s in enumerate(rows):
        quote.append(
            dict(
                op="quote",
                pin=model,
                history=[1 if x else -1 for x in first[: j + 1]],
                price=s["price"],
            )
        )
    requests = call(binary, db, quote)
    wanted = [i for i, r in enumerate(requests) if r["quote"]["buy"]]
    signs, paid = replay("secondary", wanted, 1, "execute")
    observed = dict(zip(wanted, signs))
    answers = call(
        binary,
        db,
        [
            dict(
                q,
                op="answer",
                **({"second": 1 if observed[i] else -1} if i in observed else {})
            )
            for i, q in enumerate(quote)
        ],
    )
    grant = [i for i, a in enumerate(answers) if a["action"] == 1]

    def apply(tag, ix):
        hit, cost = replay(tag, ix, 2, "execute")
        satisfied = {i for i, y in zip(ix, hit) if y}
        other = [i for i in all_ids if i not in satisfied]
        complete, extra = replay(tag + "-fallback", other, 2, "compact")
        assert all(complete)
        return cost + extra, len(satisfied)

    # Matched counts within price strata. The random arm pays for its own checks.
    rng = random.Random(seed + 101)
    random_ids = []
    for price in [1, 3]:
        indices = [i for i in all_ids if rows[i]["price"] == price]
        random_ids.extend(rng.sample(indices, sum(i in wanted for i in indices)))
    samples, random_cost = replay("random-secondary", sorted(random_ids), 1, "execute")
    random_grant = set()
    no_check = [i for i, r in enumerate(requests) if r["quote"]["first_action"] == 1]
    # Use the fitted conditional action in the forced-check arm too.
    for i, y in zip(sorted(random_ids), samples):
        if requests[i]["quote"]["second_positive" if y else "second_negative"] == 1:
            random_grant.add(i)
        else:
            random_grant.discard(i)
    random_grant.update(i for i in no_check if i not in random_ids)
    assert sum(rows[i]["price"] for i in random_ids) == sum(
        a["charged"] for a in answers
    )
    history = [i for i, q in enumerate(quote) if sum(q["history"]) > 0]
    # The target labels and the results of these independent trials are scorer-only.
    select, hits = apply("select", grant)
    no_purchase, _ = apply("no-purchase", no_check)
    historical, _ = apply("history", history)
    random_apply, _ = apply("matched", sorted(random_grant))
    always, possible = apply("always", all_ids)
    fresh, _ = apply("fresh", [])
    ordered, cost = replay("order", all_ids, 2, "order")
    assert pins[name + "-order"] == pins[name + "-always"]
    assert (
        cost
        == costs[name + "-always"]["site_calls"]
        + costs[name + "-always"]["projection_calls"]
    )
    assert sum(ordered) == possible
    assert [1 if x else -1 for x in first] == [s["first"] for s in rows]
    assert all((1 if y else -1) == rows[i]["second"] for i, y in observed.items())
    assert [1 if x else -1 for x in ordered] == [s["target"] for s in rows]
    return Counter(
        dict(
            cases=len(rows),
            offered=len(grant),
            hits=hits,
            possible=possible,
            checked=len(wanted),
            primary=free,
            secondary=paid,
            select=select,
            with_checks=select + paid,
            total=select + paid + free,
            always=always,
            compact=fresh,
            no_purchase=no_purchase,
            history=historical,
            random_checks=random_cost,
            random_apply=random_apply,
            random_with_checks=random_cost + random_apply,
        )
    )


with tempfile.TemporaryDirectory() as d:
    base = Path(d)
    db = base / "model"
    (fitted,) = call(
        binary, db, [dict(op="fit", training=build(31001, 32), check=build(31002, 16))]
    )
    model = fitted["pin"]
    assert model == json.loads(Path("result.json").read_text())["fit"]["pin"]
    pins = {}
    costs = {}
    ok, p = stage(
        "source",
        [
            world(101 + i, "arithmetic", ["a", "b"][i % 2], 10 + i % 6, True)
            for i in range(20)
        ],
        "teach",
    )
    assert all(ok)
    prior = dict(path=str(base / "source"), pin=p)
    report = {}
    total = Counter()
    for i, g in enumerate(build(31004, 2)):
        domain = ["arithmetic", "duel", "relation"][i % 3]
        name = str(i) + "-" + domain + "-" + g["id"].split("/")[1]
        report[name] = examine(name, domain, g, 70000 + i * 100)
        total.update(report[name])
    print(
        json.dumps(
            dict(
                model=model,
                prior=p,
                totals=total,
                groups=report,
                pins=pins,
                costs=costs,
            ),
            sort_keys=True,
            indent=2,
        )
    )
