"""Paired continuation diagnostics. Preserve producer and panel boundaries."""

import json
from pathlib import Path
from hashlib import sha256

raw = Path("fixtures/continuation.json").read_bytes()
assert (
    sha256(raw).hexdigest()
    == "71619a850fd0e23364686a4204cc301bd6819a1eb46cbe0d6881d02fe09156ad"
)
fixture = json.loads(raw)
report = {}
for name, run in fixture["data"].items():
    rows = run["results"]
    assert len({r["group"] for r in rows}) == len(rows) == 192
    panels = []
    for panel in [rows[:96], rows[96:]]:
        for r in panel:
            for k in ["withdraw", "once", "repeat"]:
                h, t, v = r[k]
                assert v == 10 * h - t
        delta = [r["repeat"][2] - r["once"][2] for r in panel]
        panels.append(
            dict(
                net=sum(delta),
                gains=sum(x > 0 for x in delta),
                losses=sum(x < 0 for x in delta),
                ties=delta.count(0),
                hits=sum(r["repeat"][0] - r["once"][0] for r in panel),
                excess=sum(r["repeat"][1] - r["once"][1] for r in panel),
            )
        )
    report[name] = panels
print(json.dumps(report, indent=2))
