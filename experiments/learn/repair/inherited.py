"""Call a frozen arithmetic producer only through its public CLI."""

import hashlib, itertools, json, os, subprocess, sys
from pathlib import Path


def acquire(directory):
    exe = Path(
        os.environ.get(
            "INVENT",
            Path.home()
            / "chris-source/knotrail-learn-qualification/LEARN-INVENT-001/bin/invent",
        )
    )
    assert (
        hashlib.sha256(exe.read_bytes()).hexdigest()
        == "c29049c763587e22ad1199744bbb1524f2a8e20a753c6794263b1f9d9a62498f"
    )
    operations = []

    def invoke(op, pin=None, **kwargs):
        result = json.loads(
            subprocess.check_output(
                [exe, directory / "signed.db"],
                input=json.dumps(dict(op=op, pin=pin, **kwargs)) + "\n",
                text=True,
            )
        )
        assert result["ok"], result
        operations.append([op, pin, result.get("pin"), result.get("search")])
        return result

    pool = list(itertools.product(range(-2, 3), repeat=2))

    def search(pin, lessons, commit=False):
        return invoke(
            "search",
            pin,
            lessons=lessons,
            pool=pool,
            depth=3,
            small=True,
            guard=True,
            loops=False,
            commit=commit,
        )

    teach = [[x, y, x + x] for x in (-2, -1, 1, 2) for y in (0, 1, 3)]
    sign = [
        [x, y, 1 if x == y else -1] for x, y in itertools.product((-1, 1), repeat=2)
    ]
    initial = search(None, teach)["search"]
    while initial["next"] is not None:
        x, y = initial["next"]
        teach.append([x, y, x + x])
        initial = search(None, teach)["search"]
    root = search(None, teach, True)["pin"]
    off = search(root, sign)["search"]
    p = invoke("promote", root, id=1, enabled=True)["pin"]
    child = search(p, sign, True)
    installed = child["pin"]
    cold = invoke("read", installed)
    cut = invoke("promote", installed, id=1, enabled=False)["pin"]
    lost = search(cut, sign)["search"]
    restored = invoke("promote", cut, id=1, enabled=True)["pin"]
    assert search(restored, sign)["search"] == child["search"]
    assert off["matches"] == lost["matches"] == 0 and child["search"]["matches"] == 8
    points = list(itertools.product(range(30, 47), repeat=2))
    answers = [
        invoke("predict", v, id=2, inputs=points)["answers"]
        for v in [installed, cut, restored]
    ]
    assert answers[0] == answers[1] == answers[2]
    assert [n for n, _ in answers[0]] == [1 if x == y else -1 for x, y in points]
    return dict(
        log=operations,
        producer=cold,
        inputs=points,
        answers=answers[0],
        execution_visits=sum(v for n, v in answers[0]) * 3,
    )


if __name__ == "__main__":
    print(json.dumps(acquire(Path(sys.argv[1]))))
