"""Render a portable, offline page from the actual search history."""

import json
from pathlib import Path

data = json.loads(Path("../invent/results/chain.json").read_text())["chain"]
stages = []
for i, (d, s) in enumerate(
    zip(data["library"]["definitions"], data["stages"], strict=True)
):
    steps = s["steps"]
    assert steps[-1]["definition"] == d["body"]
    assert s["qualifications"][i]["failed"] == 0
    if i:
        assert s["without"]["matches"] == 0
    stages.append(
        dict(
            term=d["body"],
            pin=s["pin"],
            lessons=d["lessons"],
            fresh=s["qualifications"][i]["n"],
            signatures=[a["signatures"] for a in steps],
            tried=steps[-1]["tried"],
            off=s["without"]["tried"],
            matches=steps[-1]["matches"],
        )
    )
print(
    Path("site/template.html").read_text().replace("__DATA__", json.dumps(stages)),
    end="",
)
