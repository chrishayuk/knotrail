"""Public authority verification. Held labels never enter predict."""

from chain import call
import tempfile
import json
from pathlib import Path


def assess(db, train, test, mode):
    def rpc(op, **kw):
        return call(db, op, exe="authority", **kw)

    report = rpc("fit", mode=mode, rows=train)
    pin = report["pin"]
    assert report == rpc("read", pin=pin)
    receipt = rpc("predict", pin=pin, rows=test)
    assert receipt == rpc("predict", pin=pin, rows=test)
    return receipt


def smoke(root):
    r = dict(arm="candidate", permission="once", pin="a", base=0.5, offer="same")
    train = [
        dict(r, group=str(i), event=str(2 * i + j), attrs=[j, j], gain=1 - 2 * j)
        for i in range(12)
        for j in range(2)
    ]

    def q(n, a, b):
        return dict(r, group="out", event=str(n), attrs=[a, b])

    queries = [
        q(1, 0, 0),
        q(2, 0, 1),
        q(3, 1, 1),
        dict(q(4, 0, 0), pin="b"),
        dict(q(5, 0, 0), permission="repeat"),
        q(6, 0, 0),
        dict(q(6, 0, 0), offer="other"),
    ]
    a = assess(root / "a", train, queries, "context")
    assert a["selected"] == [[0], [1]]
    assert [r["choice"] for r in a["events"]] == ["same", None, None, None, None, None]
    assert a["events"][1]["disagreement"]
    b = call(root / "a", "predict", exe="authority", pin=a["pin"], rows=queries[:-1])
    assert b["events"][:-1] == a["events"][:-1] and b["events"][-1]["choice"] == "same"
    assert a == call(root / "a", "predict", exe="authority", pin=a["pin"], rows=queries)
    return a


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(smoke(Path(tmp)), indent=2))
