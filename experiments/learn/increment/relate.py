"""Public opaque development probes with event withdrawal and restoration."""

import json
import os
from pathlib import Path
import subprocess

cases = list(map(json.loads, Path("fixtures/relate.jsonl").read_text().splitlines()))


def run(data):
    payload = "".join(json.dumps(r) + "\n" for r in data)
    output = subprocess.check_output(
        [Path(os.environ["BIN"]) / "relate"], input=payload, text=True
    )
    return list(map(json.loads, output.splitlines()))


rows = run(cases)
assert rows[0] == rows[-1] and rows == run(cases)
assert [q["selected"] for q in rows[0]["rows"]] == ["m", "m", None, "n", None, None]
assert rows[0]["rows"][2]["tie"] and not rows[0]["rows"][5]["tie"]
for case, row in zip(cases, rows, strict=True):
    assert all(
        not set(case["withhold"]).intersection(q["witnesses"]) for q in row["rows"]
    )
a = cases[0]
assert all(
    not r["ok"]
    for r in run(
        [
            a | dict(withhold=["?"]),
            a | dict(labels=[]),
            a | dict(records=a["records"] * 2),
        ]
    )
)
assert run([a | dict(records=a["records"][::-1])])[0] == rows[0]
print(json.dumps(rows, indent=2))
