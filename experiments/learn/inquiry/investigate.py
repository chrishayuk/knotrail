"""Investigator receives no targets except observations already acquired."""

import json
import os
import random
import subprocess
from functools import lru_cache
from collections import defaultdict
from pathlib import Path

BIN = Path(os.environ["BIN"])
worker = subprocess.Popen(
    [BIN / "investigate"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
)


def ask(panel):
    worker.stdin.write(json.dumps(panel, separators=(",", ":")) + "\n")
    worker.stdin.flush()
    reply = json.loads(worker.stdout.readline())
    assert reply["ok"], reply
    return reply


def cold(db, op, ok=True, exe="investigate", **req):
    res = json.loads(
        subprocess.check_output(
            [BIN / exe, db], input=json.dumps(dict(op=op, **req)) + "\n", text=True
        )
    )
    assert res["ok"] == ok, res
    return res


def advance(p, q, y):
    assert 0 < p["costs"][q] <= p["budget"]
    return dict(
        p, observations=p["observations"] + [[q, y]], budget=p["budget"] - p["costs"][q]
    )


def compile_index(p):
    # Group bit masks by outcome. Static panel compilation is charged separately.
    index = []
    for column in zip(*p["rows"], strict=True):
        masks = defaultdict(int)
        for i, y in enumerate(column):
            masks[y] |= 1 << i
        index.append(dict(masks))
    return index


def mask(p, index):
    ids = (1 << len(p["rows"])) - 1
    for q, y in p["observations"]:
        ids &= index[q].get(y, 0)
    return ids


def splits(ids, index, costs, b):
    for q, c in enumerate(costs):
        if 0 < c <= b:
            parts = [v & ids for v in index[q].values() if v & ids]
            if len(parts) > 1:
                yield q, c, parts


def indexed(ids, index, costs, b, mode="split"):
    # Independent bitset baseline. No fit or learning.
    best = None
    for q, c, parts in splits(ids, index, costs, b):
        counts = [k.bit_count() for k in parts]
        score = ids.bit_count() ** 2 - sum(n * n for n in counts)
        if mode == "unit":
            c = 1
        if mode == "minimax":
            score = ids.bit_count() - max(counts)
        if (
            best is None
            or score * best[1] > best[0] * c
            or (score * best[1] == best[0] * c and c < best[1])
        ):
            best = score, c, q
    return None if best is None else best[2]


def exact(p, index):
    # Bellman search for maximum count of identifiable full response vectors
    # under the cap, then minimum total spend over uniform surviving row IDs.
    @lru_cache(None)
    def plan(ids, b):
        n = ids.bit_count()
        if all(sum(bool(m & ids) for m in col.values()) == 1 for col in index):
            return n, 0, None
        best = (0, 0, None)
        for q, c, parts in splits(ids, index, p["costs"], b):
            child = [plan(group, b - c) for group in parts]
            score = sum(x[0] for x in child), -n * c + sum(x[1] for x in child)
            if score > best[:2]:
                best = (*score, q)
        return best

    return plan


def run(p, truth, policy, index, seed=0, plan=None):
    # The only contact with truth is for selected responses and final scoring.
    ids = mask(p, index)
    c = p["costs"]
    rng = random.Random(seed)
    path = []
    spent = 0
    work = 0
    budget = p["budget"]
    pool = [
        q
        for q, cost in enumerate(c)
        if cost and all(x != q for x, _ in p["observations"])
    ]
    if policy == "random":
        rng.shuffle(pool)
    if policy == "cheap":
        pool.sort(key=c.__getitem__)
    while ids:
        if policy == "worker":
            r = ask(p)
            work += sum(r["work"].values())
            assert sum(1 << i for i in r["survivors"]) == ids
            q = r["next"]
            assert q == indexed(ids, index, c, budget)
        elif policy == "optimal":
            q = plan(ids, budget)[2]
        elif policy in ("split", "unit", "minimax"):
            q = indexed(ids, index, c, budget, policy)
        elif policy == "random_split":
            opts = [t[0] for t in splits(ids, index, c, budget)]
            q = rng.choice(opts) if opts else None
        elif policy == "none":
            q = None
        else:
            if policy != "exhaustive" and not any(
                sum(bool(x & ids) for x in col.values()) > 1 for col in index
            ):
                break
            q = next((q for q in pool if c[q] <= budget), None)
            if q is not None:
                pool.remove(q)
        if q is None:
            break
        y = truth[q]
        path.append(q)
        spent += c[q]
        budget -= c[q]
        ids &= index[q].get(y, 0)
        if policy == "worker":
            p = advance(p, q, y)
    survivors = [i for i in range(len(p["rows"])) if ids >> i & 1]
    correct = sum(
        bool(ids) and all(p["rows"][h][q] == y for h in survivors)
        for q, y in enumerate(truth)
    )
    return dict(
        path=path,
        cost=spent,
        queries=len(path),
        survivors=len(survivors),
        correct=correct,
        complete=int(correct == len(truth)),
        work=work if policy == "worker" else None,
    )


def summarize(runs):
    return dict(
        n=len(runs),
        **{
            k: (sum(r[k] for r in runs) if runs[0][k] is not None else None)
            for k in ("complete", "queries", "cost", "work")
        },
    )


def transfer(tmp):
    report = {}
    for name in ["lexical", "maths", "zero", "maths9"]:
        f = Path("fixtures") / (name.rstrip("9") + ".json")
        p = json.loads(f.read_text())
        truth = p.pop("truth")
        if name == "maths9":
            p["budget"] = 9
        index = compile_index(p)
        plan = exact(p, index)
        ids = mask(p, index)
        assert truth in p["rows"]
        worlds = [row for h, row in enumerate(p["rows"]) if ids >> h & 1]
        out = {}
        for policy in [
            "none",
            "fixed",
            "cheap",
            "random",
            "random_split",
            "unit",
            "minimax",
            "split",
            "worker",
            "optimal",
            "exhaustive",
        ]:
            base = p if policy != "exhaustive" else dict(p, budget=sum(p["costs"]))
            res = run(base, truth, policy, index, plan=plan)
            all_runs = [
                run(base, w, policy, index, seed, plan)
                for w in worlds
                for seed in range(64 if policy.startswith("random") else 1)
            ]
            out[policy] = dict(supplied=res, alternatives=summarize(all_runs))
        db = tmp / name
        rr = cold(db, "fit", panel=p)
        pins = [rr["pin"]]
        path = []
        while rr["next"] is not None:
            q = rr["next"]
            path.append(q)
            rr = cold(db, "append", pin=rr["pin"], observation=[q, truth[q]])
            assert rr == cold(db, "read", pin=rr["pin"])
            pins.append(rr["pin"])
        assert path == out["worker"]["supplied"]["path"]
        assert out["optimal"]["alternatives"]["complete"] == plan(ids, p["budget"])[0]
        assert out["optimal"]["alternatives"]["cost"] == -plan(ids, p["budget"])[1]
        report[name] = dict(
            results=out,
            pins=pins,
            worlds=len(worlds),
            distinct=len(set(map(tuple, worlds))),
            final=rr["stop"],
            states=plan.cache_info().currsize,
            agreement=rr["agreement"],
            budget=p["budget"],
            probes=len(truth),
        )
    assert report["maths9"]["results"]["worker"]["alternatives"]["complete"] == 0
    assert report["maths9"]["results"]["optimal"]["alternatives"]["complete"] == 8
    return report


def arithmetic(tmp):
    probes = [(2, 2), (0, 0), (1, 1), (2, 3), (3, 2), (4, 4)]
    # Other distinguishing probes exist but are more expensive.
    p = dict(
        rows=[[a + b for a, b in probes], [a * b for a, b in probes]],
        costs=[1, 1, 4, 1, 2, 0],
        observations=[[0, 4], [1, 0]],
        budget=5,
    )
    first = ask(p)
    assert first["next"] == 3 and first["state"] == "provisional"
    assert ask(dict(p, costs=[1, 1, 0, 0, 0, 0]))["stop"] == "no_distinguishing_probe"
    assert ask(dict(p, budget=0))["stop"] == "budget"
    runs = []
    for y in [5, 6, 7]:
        db = tmp / f"example-{y}"
        root = cold(db, "fit", panel=p)
        end = cold(db, "append", pin=root["pin"], observation=[3, y])
        assert end == cold(db, "read", pin=end["pin"])
        assert root == cold(db, "read", pin=root["pin"])
        assert end["state"] == ("contradicted" if y == 7 else "established")
        assert (
            "stale"
            in cold(db, "append", False, pin=root["pin"], observation=[3, 5])["error"]
        )
        off = cold(db, "withdraw", pin=end["pin"], occurrence=2)
        assert off["next"] == 3
        on = cold(db, "restore", pin=off["pin"], occurrence=2)
        assert on["content"] == end["content"] and on["pin"] != end["pin"]
        runs.append(dict(y=y, state=end["state"], pin=end["pin"], restored=on["pin"]))
    return dict(probes=probes, first=first, runs=runs)


def many():
    # 512 competing functions: independent binary decisions in nine contexts.
    # Shuffled repeated and differently priced tests plus constant probes.
    res = {}
    for seed in range(8):
        rng = random.Random(6000 + seed)
        probes = [(q, c) for q in range(9) for c in [1, 2, 5]] + [(9, 1)] * 12
        rng.shuffle(probes)
        p = dict(
            rows=[[(i >> q) & 1 for q, _ in probes] for i in range(512)],
            costs=[c for _, c in probes],
            observations=[[probes.index((9, 1)), 0]],
            budget=12,
        )
        index = compile_index(p)
        truth = p["rows"][rng.randrange(512)]
        # The 9 independent binary outcomes need >=9 unit queries.
        # Factor the exhaustive search by dropping dominated duplicates.
        cheapest = [probes.index((q, 1)) for q in range(9)]

        def plan(ids, b):
            return (
                None,
                None,
                next(
                    (
                        q
                        for q in cheapest
                        if sum(bool(x & ids) for x in index[q].values()) > 1
                    ),
                    None,
                ),
            )

        for policy in [
            "worker",
            "split",
            "unit",
            "minimax",
            "cheap",
            "fixed",
            "random",
            "random_split",
            "optimal",
            "exhaustive",
        ]:
            base = p if policy != "exhaustive" else dict(p, budget=sum(p["costs"]))
            runs = [
                run(base, truth, policy, index, t + seed * 100, plan)
                for t in range(64 if policy.startswith("random") else 1)
            ]
            res.setdefault(policy, []).extend(runs)
    return {k: summarize(v) for k, v in res.items()}


if __name__ == "__main__":
    import tempfile

    with tempfile.TemporaryDirectory() as d:
        print(
            json.dumps(
                dict(
                    transfer=transfer(Path(d)),
                    arithmetic=arithmetic(Path(d)),
                    many=many(),
                ),
                indent=2,
            )
        )
