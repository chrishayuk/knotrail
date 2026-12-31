"""Independent arithmetic and public receipt checks. No use by proposal search."""

from pathlib import Path
import json, subprocess, sys

d = Path(sys.argv[1])


def read(name):
    return json.loads((d / (name + ".json")).read_text())


def price(b):
    return b["audits"] * 1000 + b["steps"] + 10 * (b["uses"] + b["edits"])


def summary(rows):
    for i in range(len(rows[0])):
        a = dict(assessment=0, bill=0, effective=0, grants=0, harm=0, pay=0)
        for row in rows:
            v = row[i]
            x = v["decision"]
            y = v["realised"]
            bill = price(x["bill"])
            a["bill"] += bill
            a["pay"] -= bill
            a["assessment"] += price(v["study_only"])
            assert x["granted"] == (y is not None)
            if y:
                gain = int(y["delta"] * 100000000 / y["n"])
                a["effective"] += int(y["effect"] > 0)
                a["grants"] += 1
                a["harm"] += int(min(y["protected"]) < 0)
                a["pay"] += (
                    gain
                    if gain > bill and y["effect"] > 0 and min(y["protected"]) >= 0
                    else -abs(gain)
                )
        yield a


tr = read("train")
for n in range(2):
    assert list(summary(tr["fit_trace"][16 * n : 16 * n + 16])) == tr["phases"][n]
assert list(summary(tr["meta_trace"])) == tr["meta"]
for name in ["held", "shift"]:
    x = read(name)
    assert list(summary(x["runs"])) == x["scores"]
    assert all(r[0] == r[2] == r[3] for r in x["runs"])
assert not tr["approved"]
pin = tr["pins"][1]
args = [sys.argv[2], "offers", d / "judgement.db", pin]


def probe(rows, ok=True):
    p = subprocess.run(args, input=json.dumps(rows), text=True, capture_output=True)
    assert (p.returncode == 0) == ok
    if ok:
        return json.loads(p.stdout)


small = read("panel")["small"]
res = probe(small)
assert not any(res["purchase_if_reviewed"])
assert all(
    small[i]["effect"] > 0 and min(small[i]["protected"]) >= 0 for i in res["screen"]
)
p = dict(n=10, delta=123, effect=1, protected=[0] * 4, discordant=[2] * 4)
assert probe([dict(p, effect=0), p, p])["screen"] == [1]
probe([dict(p, discordant=[1] * 4)], False)
probe([dict(p, truth=True)], False)
print("Verified costs, paired outcomes, grants, strategy scores and cold offers")
