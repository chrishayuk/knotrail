"""Cold structure-only screen. No joint execution, rewards or fitted labels."""

from finite import BASE, domain
from pathlib import Path
import json, sys

d = Path(sys.argv[1])
qs = json.load(open(d / "policies.json"))
model = json.load(open(d / "cold.json"))
cols = model["cols"]
assert cols == [5, 6]
decisions = []
first = second = 0
for cyclic in [False, True]:
    for onset in range(12, 37):
        compile_tree, project, _, _, clear = domain(onset, cyclic)

        def keys(q):
            a = compile_tree(q)[0]
            return (project(a, 0, True), project(a, 1, True))

        ref = keys(BASE)
        for q in qs:
            if sum(x != y for x, y in zip(q, BASE)) < 2:
                continue
            k = keys(q)
            first += k[0] == ref[0]
            second += k[1] == ref[1]
            decisions.append(k == ref)
        clear()
assert decisions == model["predictions"]
print(json.dumps(dict(lesson_mask=first, measured=second, intersection=sum(decisions))))
