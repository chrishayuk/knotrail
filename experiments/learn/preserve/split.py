from pathlib import Path
import json, sys

d = Path(sys.argv[1])
with open(d / "train.jsonl", "w") as fit, open(d / "test.jsonl", "w") as test:
    for line in open(d / "features.jsonl"):
        x = json.loads(line)
        if x["single"]:
            print(json.dumps({"attrs": x["attrs"], "label": x["label"]}), file=fit)
        else:
            assert "label" not in x
            print(json.dumps(x["attrs"]), file=test)
