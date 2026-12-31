"""Post hoc paired consequence audit on the frozen decisions."""

from study import build, ask, value
from smoke import call
from pathlib import Path
from collections import defaultdict, Counter
import tempfile, json, sys, hashlib

binary = sys.argv[1]
with tempfile.TemporaryDirectory() as d:
    db = Path(d) / "core"
    (fit,) = call(
        binary, db, [dict(op="fit", training=build(31001, 32), check=build(31002, 16))]
    )
    held = build(31003, 48)
    records = ask(binary, db, fit["pin"], held)
expected = json.loads(Path("result.json").read_text())
assert (
    hashlib.sha256(json.dumps(records, sort_keys=True).encode()).hexdigest()
    == expected["decision_digest"]
)
counts = defaultdict(Counter)
for i, g in enumerate(held):
    name = g["id"].split("/")[1]
    actions = records[i * 18 : i * 18 + 18]
    if name == "return":
        for method in ["adaptive", "never", "immediate"]:

            def action(j):
                if method == "immediate":
                    return g["rows"][j]["first"]
                if method == "never":
                    return actions[j]["quote"]["first_action"]
                return actions[j]["action"]

            original = g["rows"][0]["target"]
            assert original == -g["rows"][6]["target"] == g["rows"][12]["target"]
            before = any(action(j) == original for j in range(6))
            during = any(action(j) == -original for j in range(6, 12))
            delay = next((j - 12 for j in range(12, 18) if action(j) == original), 6)
            counts["return_" + method].update(
                dict(
                    initial=before,
                    intervening=during,
                    correct_at_return=delay == 0,
                    all_three_phases=before and during and delay < 6,
                    all_three_without_delay=before and during and delay == 0,
                    final_six_correct=sum(action(j) == original for j in range(12, 18)),
                )
            )
    for s, r in zip(g["rows"], actions):
        if r["quote"]["buy"]:
            a = r["quote"]["first_action"]
            b = r["action"]
            delta = value(b, s["target"]) - value(a, s["target"])
            for part in (
                name,
                "novel_sensor" if name == "reversed_sensor" else "ordinary",
            ):
                counts[part].update(
                    dict(
                        free_abstain=a == 0,
                        same=a == b,
                        better=delta > 0,
                        worse=delta < 0,
                        unchanged=delta == 0,
                        gross=delta,
                        fees=s["price"],
                        net=delta - s["price"],
                    )
                )
for part in ("ordinary", "shift"):
    t = expected["totals"][part]
    assert (
        counts["ordinary" if part == "ordinary" else "novel_sensor"]["net"]
        == t["adaptive"]["net"] - t["never"]["net"]
    )
print(json.dumps(counts, indent=2, sort_keys=True))
