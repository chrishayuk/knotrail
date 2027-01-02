"""Independent check of learned decisions through the pin-bound, label-free interface."""

from campaign import data, stream
from pathlib import Path
import json
import subprocess
import sys
from tempfile import TemporaryDirectory

w = sys.argv[1]
baseline = json.load(open("result.json"))
with TemporaryDirectory() as tmp:
    db = Path(tmp) / "study"
    p = subprocess.check_output(
        [w, db], input=json.dumps(dict(op="fit", data=data())), text=True
    ).strip()
    assert baseline["model"]["pin"] == p

    def consult(bits):
        cases = sorted(set(bits))
        r = subprocess.check_output(
            [w, db, p],
            input="".join(
                json.dumps(dict(op="next", observations=b)) + "\n" for b in cases
            ),
            text=True,
        )
        return dict(
            zip(cases, [json.loads(v)["next"] for v in r.splitlines()], strict=True)
        )

    for law in baseline["waiting"]:
        rows = [stream(21000 + i, law) for i in range(128)]
        histories = [() for _ in rows]
        purchases = [[] for _ in rows]
        for j in range(3):
            quotes = consult(histories)
            for i, x in enumerate(rows):
                t = quotes[histories[i]]
                assert t % 4 == 0 and (not purchases[i] or t > purchases[i][-1])
                purchases[i].append(t)
                histories[i] += (bool((x >> t) & 1),)
        assert all(t is None for t in consult(histories).values())
        net = good = miss = children = 0
        for x, times in zip(rows, purchases):
            active = False
            seen = set()
            for i in range(64):
                if i in times:
                    net -= 1
                    active = bool((x >> i) & 1)
                elif active:
                    active = bool((x >> i) & 1)
                    if active:
                        net += 4
                        good += 1
                        seen.add(i % 2)
                    else:
                        net -= 8
                        miss += 1
            children += len(seen) == 2
        saved = baseline["waiting"][law]["total"]["learned"]
        assert [net, good, miss, children] == [
            saved[k] for k in ("net", "good", "bad", "acquired")
        ]
    invalid = subprocess.run(
        [w, db, p],
        input='{"op":"next","observations":[],"target":true}\n',
        text=True,
        capture_output=True,
    )
    assert invalid.returncode != 0
    print("768 three-audit paths independently replayed. Unexpected target rejected.")
