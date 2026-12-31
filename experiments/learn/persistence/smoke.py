import json, subprocess, sys, tempfile
from pathlib import Path


def call(binary, db, requests):
    data = "".join(json.dumps(x) + "\n" for x in requests)
    proc = subprocess.run(
        [binary, db], input=data, text=True, capture_output=True, check=True
    )
    rows = [json.loads(x) for x in proc.stdout.splitlines()]
    assert len(rows) == len(requests)
    return rows


def smoke(binary):
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "graph"
        rows = [dict(first=1, price=1, second=i, target=i) for i in [-1, 1] * 4]
        g = lambda name: dict(id=name, rows=rows)
        f = dict(
            op="fit",
            training=[dict(id=f"t{i}/a", rows=[r]) for i, r in enumerate(rows)],
            check=[g("v/a")],
        )
        a, b = call(binary, path, [dict(f, check=[g("t0/b")]), f])
        assert "error" in a and "pin" in b, (a, str(b)[:120])
        base = dict(op="answer", pin=b["pin"], history=[1], price=1)
        out = call(
            binary,
            path,
            [
                dict(op="read", pin=b["pin"]),
                base,
                dict(base, second=0),
                dict(base, second=-1),
                dict(base, price=4),
                dict(base, price=4, second=1),
                dict(base, pin="wrong"),
                dict(base, op="quote", target=1),
                dict(base, history=[-1]),
                f,
            ],
        )
        assert out[0] == b
        assert [(x["action"], x["charged"], x["status"]) for x in out[1:5]] == [
            (0, 1, "failed"),
            (0, 1, "tie"),
            (-1, 1, "observed"),
            (0, 0, "declined"),
        ]
        assert all("error" in out[i] for i in [5, 6, 7, 9])
        assert out[8]["action"] == out[8]["charged"] == 0
        print("contract checks passed")


if __name__ == "__main__":
    smoke(sys.argv[1])
