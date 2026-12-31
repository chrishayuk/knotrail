"""Fixed evidence and follow-up qualification. Historical receipts carry no grant."""

import json
from pathlib import Path
from campaign import cases

earlier = json.loads(Path("results.json").read_text())
new = json.loads(Path("expanded.json").read_text())
for name in ("sources", "recovery"):
    for family, arms in earlier[name].items():
        for arm, stats in arms.items():
            assert new[name][family][arm] == stats
for k, v in earlier["model"]["policy"].items():
    assert new["model"]["policy"][k] == v

groups = list(cases())
for key in ("long", "follow_long"):
    a = [g for name, _, g in groups if name == key]
    b = [g for name, _, g in groups if name == key.replace("long", "never")]
    assert len(a) == len(b) == 80
    for x, y in zip(a, b):
        assert x[:36] == y[:36]
    h = new["recovery"]
    assert h[key]["learn"] == h[key.replace("long", "never")]["learn"]
    assert h[key]["learn"]["recovered"] == 0
assert h["follow_long"]["reserve"]["recovered"] == 74
assert (
    h["follow_long"]["reserve"]["audits"] == h["follow_long"]["learn"]["audits"] == 160
)
assert sum(len(s) for law, _, s in groups if law.startswith("lex_")) == 2993
assert sum(h[k]["learn"]["n"] for k in h if k.startswith("lex_")) == 273

c = new["sources"]["copy"]
b = new["sources"]["concealed"]
assert (
    c["corroborate"]["duplicates"] == 0 and c["corroborate_blind"]["duplicates"] == 601
)
assert c["corroborate_blind"]["net"] == b["corroborate"]["net"]
assert c["selected"] == b["selected"]
print("Earlier score tables, paired missingness and ancestry checks passed")
