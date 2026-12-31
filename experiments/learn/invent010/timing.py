"""Sum clocks over complete fitting runs. Hold-out reads are outside these clocks."""

import json
from pathlib import Path
import sys
from statistics import median

clocks = [json.loads(Path(t).read_text()) for t in sys.argv[1:]]
for arm in ("execute", "order", "fresh", "compact"):
    source = "teach" if arm in ("execute", "order") else arm
    keys = ["source-" + source] + [
        k + "-" + arm for k in ("new", "relation", "duel", "double", "large")
    ]

    def total(run):
        columns = [sum(col) for col in zip(*(run[key] for key in keys), strict=True)]
        return columns + [sum(columns)]

    print(
        arm,
        *[median(col) / 1000 for col in zip(*(total(c) for c in clocks), strict=True)],
    )
