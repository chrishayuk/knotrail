"""Cross-check adaptive decisions on public source fixtures and generated controls."""

from chain import EXE
from plan import decide
from itertools import product, permutations
from collections import Counter
import json
import subprocess
from pathlib import Path

proc = subprocess.Popen(
    [EXE.parent / "learn-plan", "fixtures/planning.json"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    text=True,
)


def request(panel):
    proc.stdin.write(json.dumps(panel) + "\n")
    proc.stdin.flush()
    r = json.loads(proc.stdout.readline())
    assert r["ok"], r
    return r


def verify(panel):
    out = {}
    for d in (1, 2, 3, "exact"):
        p = dict(panel, depth=d)
        rust = request(p)
        diagnostic = decide(p)
        for field in ["next", "success", "cost_sum", "survivors"]:
            assert rust[field] == diagnostic[field]
        out[d] = [rust["next"], rust["success"], rust["cost_sum"], rust["states"]]
    return out


def controls():
    p = json.loads(Path("../inquiry/fixtures/maths.json").read_text())
    del p["truth"]
    target = {b: verify(dict(p, budget=b)) for b in (8, 9, 10)}
    assert target[9][2][:3] == [1, 8, 72] and target[8]["exact"][1] == 0
    source = json.loads(Path("fixtures/planning.json").read_text())
    for q in source:
        verify(q)
    x = list(product(range(2), repeat=3))
    counts = Counter()
    for order in permutations(range(4)):
        rows = [
            [r[q] for q in order] for r in [(int(sum(bits) >= 2), *bits) for bits in x]
        ]
        p = dict(rows=rows, costs=[1] * 4, observations=[], budget=3)
        choices = verify(p)
        assert choices[3][1] == 8
        for policy, depth in [
            ("greedy", 1),
            ("plan", 2),
            ("plan", 3),
            ("plan", "exact"),
            ("learned", 1),
            ("inherited", 1),
        ]:
            for row in rows:
                req = dict(p, policy=policy, depth=depth)
                for step in range(4):
                    receipt = request(req)
                    q = receipt["next"]
                    if q is None:
                        break
                    req = dict(
                        req,
                        budget=req["budget"] - 1,
                        observations=req["observations"] + [[q, row[q]]],
                    )
                counts[f"{policy}/{depth}"] += int(len(receipt["survivors"]) == 1)
    proc.stdin.close()
    assert proc.wait() == 0
    return dict(
        source_panels=len(source),
        states=receipt["train_states"],
        small=target,
        majority=counts,
        n=192,
    )


print(json.dumps(controls(), indent=2))
