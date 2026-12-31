"""Cost of direct exact law calculation over the complete catalogue."""

import os, sys, json
from pathlib import Path

root = Path(__file__).resolve().parents[1] / "invent-control"
sys.path.insert(0, str(root))
os.chdir(root)
import oracle

ps = list(oracle.pool()) + [oracle.base]
assert len(ps) == 456
a, b, c = [
    oracle.family(ps, s, n, t)
    for s, n, t in [(12, 25, False), (12, 25, True), (44, 16, False)]
]
ok = [
    i
    for i in range(455)
    if all(v[i][k] >= v[-1][k] for v in [a, b] for k in [1, 2])
    and c[i][2] > c[-1][2]
    and sum(v[i][0] - v[-1][0] for v in (a, b, c)) * 100000000 > 554247426
]
assert len(ok) == 6
print(json.dumps([ps[i] for i in ok]))
