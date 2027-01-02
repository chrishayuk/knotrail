"""Forward only pilot and diagnostic counts. The selector never sees held outcomes."""

import sys, json, subprocess
from pathlib import Path

root = Path(sys.argv[1])
xs = []
for line in open(root / "panels.jsonl"):
    v = json.loads(line)
    rows = [
        dict(
            pilot_delta=x["stages"][0]["delta"],
            effect=x["stages"][0]["effect"],
            calls=[u[0] for u in x["challenge"]],
            harms=[u[2] for u in x["challenge"]],
        )
        for x in v["rows"]
    ]
    xs.append(json.dumps(rows))
out = subprocess.check_output([sys.argv[2]], input="\n".join(xs), text=True)
(root / "picks.json").write_text(
    json.dumps([json.loads(x) for x in out.splitlines()], indent=2) + "\n"
)
