"""Exact replay of every deterministic count, decision pin and continuation."""

import json
import sys
from pathlib import Path

for name, new in zip(["qualifications", "mixed"], sys.argv[1:], strict=True):

    def read(path):
        for line in Path(path).read_text().splitlines():
            yield {
                k: v
                for k, v in json.loads(line).items()
                if not k.endswith(("_us", "_ns"))
            }

    a = list(read("results/" + name + ".jsonl"))
    b = list(read(new))
    assert a == b and len(a) > 0
    print(name, len(a), "rows verified")
