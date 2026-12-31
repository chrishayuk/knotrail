"""Independent, synthetic cold-process replay. No deployment corpus."""

import json
import subprocess
import tempfile
from replay import BIN, acquire, offer


def history(d, protocol):
    db = d + "/g"
    pin, _ = acquire(db)

    def ask(op, fail=False, **args):
        result = json.loads(
            subprocess.check_output(
                [BIN / "feedback", db], input=json.dumps(dict(op=op, **args)), text=True
            )
        )
        assert result["ok"] != fail, (op, result)
        return result

    def cold(p):
        assert ask("read", pin=p["pin"]) == p
        return p

    fit = cold(
        ask(
            "fit",
            pin=pin,
            mode="context",
            protocol=protocol,
            budget=100,
            calls=[dict(id=i, definition=3, inputs=[i, 4]) for i in range(1, 7)],
            rows=[
                dict(offer("teach" + str(i)), refs=[i], gain=1 if i < 4 else -1)
                for i in range(1, 7)
            ],
        )
    )

    def choose(prev, k, group=None, assign=None, fail=False):
        r = dict(offer("case" + str(k)), refs=[1])
        if group:
            r["group"] = group
        return ask(
            "predict",
            pin=prev["pin"],
            root="r" + str(k),
            assign=assign,
            calls=[dict(id=1, definition=3, inputs=[1, 4])],
            rows=[r],
            fail=fail,
        )

    def observe(prev, amount, alt=None, ok=True, fail=False):
        a = dict(spent=alt, child="paired", complete=True) if alt is not None else None
        return ask(
            "feedback",
            pin=prev["pin"],
            child="actual",
            spent=amount,
            alternate=a,
            complete=ok,
            fail=fail,
        )

    paired = protocol == "paired"
    choose(fit, 0, "teach1", fail=True)
    a = cold(choose(fit, 1))
    assert a["decision"]["review"]
    choose(a, 2, fail=True)
    observe(a, 150, None if paired else 90, fail=True)
    b = cold(observe(a, 150, 90 if paired else None))
    observe(a, 10, 90 if paired else None, fail=True)
    assert b["ledger"][0]["credit"] == -50
    assert (b["ledger"][0]["alternate"] is not None) == paired
    c = cold(choose(b, 2, assign=False))
    assert c["decision"]["suggested"] != paired and not c["decision"]["review"]
    e = cold(observe(c, 80, 160 if paired else None))
    assert e["actual_spent"] == 230 and e["alternate_spent"] == (250 if paired else 0)
    w = cold(ask("revise", pin=e["pin"], step=1, active=False))
    assert w["actual_spent"] == 230
    restored = cold(ask("revise", pin=w["pin"], step=1, active=True))
    assert restored["content"] == e["content"] and restored["pin"] != e["pin"]
    z = cold(choose(restored, 3))
    assert z["decision"]["from_feedback"] and not z["decision"]["review"]
    last = cold(observe(z, 140, 10 if paired else None, False))
    assert last["ledger"][-1]["credit"] is None
    again = cold(choose(last, 4, group="case3"))
    assert again["decision"]["excluded_siblings"] == 1
    assert not again["decision"]["review"]
    cold(a)
    return dict(
        early=a["pin"],
        latest=again["pin"],
        ledger=last["ledger"],
        decision=again["decision"],
    )


if __name__ == "__main__":
    report = {}
    for p in ["chosen", "paired"]:
        with tempfile.TemporaryDirectory() as d:
            report[p] = history(d, p)
    print(json.dumps(report, indent=2, sort_keys=True))
