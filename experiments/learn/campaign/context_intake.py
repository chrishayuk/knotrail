"""Summarise public development counts only. No prompts or held labels are loaded."""

import hashlib
import json
import sys
from pathlib import Path

root = Path(sys.argv[1])
hashes = {}


def read(name):
    data = (root / name).read_bytes()
    hashes[name] = hashlib.sha256(data).hexdigest()
    return json.loads(data)


worker = (root / "context.sha").read_text().split()[0]
if worker != "ecea47913cac3cf29e1b9d63c87043968e723af03d3ffa9265aa3a21fd30bd73":
    raise ValueError("Expected LEARN-CONTEXT-001/1")
scores = read("scores.json")
transfer = read("transfer.json")
nuisance = read("nuisance.json")
selected = {
    f"{test}/{policy}/{stage}/{population}": scores[
        f"{test}/{policy}/{stage}/{population}"
    ]
    for test, stage, population in [
        ("perfect", 0, "held"),
        ("perfect", 1, "held"),
        ("single", 0, "held"),
        ("xor", 0, "held"),
        ("nested", 2, "held"),
        ("nested", 4, "all"),
        ("nested", 5, "all"),
    ]
    for policy in ["local", "exhaustive"]
}
selected.update({k: v for k, v in scores.items() if k.startswith("fork/")})
for row in [*selected.values(), *transfer.values(), *nuisance.values()]:
    assert row["answered"] + row["abstain"] == row["n"]
    assert row["path"] <= row["value"] <= row["answered"]
print(
    json.dumps(
        dict(
            worker=worker,
            sha256=hashes,
            performance=selected,
            transfer=transfer,
            isolation=nuisance,
        ),
        sort_keys=True,
        indent=2,
    )
)
