"""Compare whole measurements, omitting only machine-dependent elapsed times."""

import json
from pathlib import Path
import sys


def scientific(d):
    d.pop("us")
    for mode in d.get("modes", []):
        for step in mode["steps"]:
            step.pop("elapsed_us", None)
    return d


directory = Path(sys.argv[1])
for name in ("study", "reuse", "fixed", "inline", "single"):
    new = scientific(json.loads((directory / (name + ".measured")).read_text()))
    ref = json.loads((Path(__file__).parent / "results" / (name + ".json")).read_text())
    if ref != new:
        raise ValueError("Changed results for " + name)
    print(name, new["pin"], "matched")
