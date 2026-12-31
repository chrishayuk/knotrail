"""Only earlier tasks enter this process. No future input, labels, or scoring."""

from library import rpc
from pathlib import Path
import json
import sys
import hashlib


def panel(f):
    points = [(2, 2), (3, 2)] + [
        (x, y) for x in range(5) for y in range(5) if (x, y) not in [(2, 2), (3, 2)]
    ]
    return [[x, y, f(x, y)] for x, y in points]


def source(path, pins):
    histories = [
        [
            panel(f)
            for f in [
                lambda x, y: x * x - y,
                lambda x, y: y * y - x,
                lambda x, y: x * y + x,
                lambda x, y: x * y - y,
                lambda x, y: x * y + 1,
                lambda x, y: x * y - 1,
                lambda x, y: 4 * x + y,
                lambda x, y: x + 3 * y,
            ]
        ],
        [
            panel(lambda x, y, a=a, b=b: a * x + b * y)
            for a, b in [(2, 3), (3, 2), (3, 3), (4, 3), (4, 2), (2, 4), (6, 4), (3, 4)]
        ],
    ]
    for name, h in zip(["A", "B"], histories, strict=True):
        report = rpc(path, op="study", query=dict(kind="freeze", pins=pins, history=h))
        data = json.dumps(dict(source=h, report=report), indent=2).encode() + b"\n"
        (path / (name + ".json")).write_bytes(data)
        print(
            name,
            report["credit"],
            report["context"],
            report["diversity"],
            hashlib.sha256(data).hexdigest(),
            flush=True,
        )


if __name__ == "__main__":
    root = Path(sys.argv[1])
    source(root, [r["pin"] for r in json.loads((root / "library.json").read_text())])
