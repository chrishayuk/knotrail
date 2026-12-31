"""Optional independent reproduction of RESIDUAL from the public local archive."""

import hashlib
import sys
import json
from pathlib import Path

root = Path(sys.argv[1])
sys.path.insert(0, str(root / "tools/residual"))
from common import RAW, read  # noqa: E402
from economy import replay  # noqa: E402

rows = [
    r
    for r in read("worlds", RAW)
    if r["family"] in ("union", "salt", "shuffle") and r["seed"] >= 32
]
assert len(rows) == 576
out = {}
for arm in ["edit", "fixed", "count"]:
    data = [replay(r, arm) for r in rows]
    out[arm] = {k: sum(rec[k] for rec in data) for k in data[0]}
    if arm == "edit":
        base = data
    else:
        out[arm]["changed"] = sum(
            (a["missed"], a["damage"]) != (b["missed"], b["damage"])
            for a, b in zip(data, base, strict=True)
        )
assert (
    out["edit"]["passes"] - out["fixed"]["passes"] == 270
    and out["fixed"]["exact"] == 281
)
out["files"] = {
    str(f.relative_to(root)): hashlib.sha256(f.read_bytes()).hexdigest()
    for f in [
        RAW / "worlds.jsonl.gz",
        *[
            root / "tools/residual" / f
            for f in ["common.py", "economy.py", "search.py"]
        ],
    ]
}
print(json.dumps(out, indent=2))
