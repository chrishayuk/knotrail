"""Exploratory candidate ordering sensitivity on the six fixed exposed goals."""

from library import rpc
import json
import sys
from pathlib import Path


def sensitivity(root):
    panels = json.loads((root / "matrix.json").read_text())
    result = []
    for d in panels:
        out = d["report"]
        assert out["direct"]["signatures"] == 0
        # Independent target vector is provided by the evaluation harness.
        row = rpc(
            root,
            op="study",
            query=dict(
                kind="sweep",
                pins=out["pins"],
                examples=d["examples"],
                inputs=d["inputs"],
            ),
        )
        values = []
        f = [
            pow,
            lambda x, y: x * x + y,
            lambda x, y: x * x * y,
            lambda x, y: 2 * x + 5 * y,
            lambda x, y: 4 * x + 4 * y,
            lambda x, y: 5 * x + y,
        ][len(result)]
        for offers in row["reports"]:
            assert sum(r["stats"]["candidates"] for r in offers) == 415824
            valid = [r for r in offers if r["signatures"]]
            if (
                not valid
                or any(r["signatures"] != 1 for r in valid)
                or any(r["signature"] != valid[0]["signature"] for r in valid)
            ):
                values.append(0)
            else:
                winner = min(valid, key=lambda r: r["grid_cost"])
                values.append(
                    int(
                        all(
                            v == f(*pt)
                            for (v, _), pt in zip(
                                winner["rows"], d["inputs"], strict=True
                            )
                        )
                    )
                )
        result.append(values)
    data = dict(
        per_task=result,
        counts=list(map(sum, result)),
        per_seed=list(map(sum, zip(*result))),
    )
    print(data)
    (root / "sweep.json").write_text(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    sensitivity(Path(sys.argv[1]))
