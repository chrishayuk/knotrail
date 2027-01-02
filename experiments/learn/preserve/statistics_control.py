"""Use exactly the prior paired screens on the regenerated counts."""

from pathlib import Path
import numpy as np
import sys, json
from scipy.stats import binom
from scipy.special import betainc, betaincinv

src = Path(__file__).resolve().parents[1] / "preservation"
code = (src / "score.py").read_text()
exec(code[code.index("def intervals(") : code.index("def summary(")])
panels = [json.loads(v) for v in sys.stdin]
ref = json.load(open(src / "report.json"))
bill = ref["bill"]
for i, n in enumerate([128, 640, 2048]):
    rows = [[x["stages"][i] for x in p["rows"]] for p in panels]
    for looks in [1, 3]:
        methods, screen, _ = decisions(rows, n, looks)
        if looks == 1:
            for name, r in methods.items():
                assert (
                    np.sum((r == 1) & screen) == ref["fixed"][str(n)][name]["qualified"]
                )
print(
    json.dumps(dict(panels=len(panels), policies=len(rows[0]), stages=[128, 640, 2048]))
)
