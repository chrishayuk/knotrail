import os, json, sys, subprocess, hashlib, time, random
from pathlib import Path

ROOT = Path(__file__).resolve().parent
WORK = Path(os.environ["WORK"])
ARCH = Path(
    os.environ.get(
        "PRIOR",
        Path.home()
        / "chris-source/knotrail-learn-qualification/LEARN-INVENT-REPAIR-033-048",
    )
)
BIN = Path(os.environ["CARGO_TARGET_DIR"]) / "release"
sys.path.insert(0, str(ROOT.parent / "justify"))
from study import board, unpack, call, save, digest, order


def sample(p, k, perm=None):
    b = board(p)
    if perm is None:
        perm = range(42)
    return dict(
        key=k,
        facts=sorted(
            [*divmod(perm[x * 6 + y], 6), z]
            for x, c in enumerate(b)
            for y, z in enumerate(c)
        ),
    )


def data(perm=None):
    lines = (ARCH / "roots.txt").read_text().splitlines()[3072:9216]
    return [
        [
            (sample(p, k, perm), y == 1)
            for p, s in map(unpack, lines[j : j + g])
            for k, y in enumerate(s)
            if y != -2
        ]
        for j, g in [(0, 2048), (2048, 1024), (3072, 3072)]
    ]


def worker(name, mode, req):
    return call([BIN / "addresses", mode, WORK / (name + ".db")], req)


def fit(name, parts, prefix=False, **kwargs):
    payload = dict(zip(["fit", "review", "extra"], parts))
    if prefix:
        payload["prefix"] = True
    payload.update(kwargs)
    payload["source"] = digest(payload)
    t = time.perf_counter()
    z = worker(name, "fit", payload)
    seconds = time.perf_counter() - t
    info = worker(name, "inspect", {})
    assert (
        info["pin"] == z["pin"]
        and info["plan"] == z["plan"]
        and len(info["rules"]) == z["n"]
    )
    z.update(
        source=payload["source"],
        sizes=list(map(len, parts)),
        probes=sum(c["attempts"] for r in z["trials"] for c in r["counts"])
        + sum(c["attempts"] for c in z["work"]),
        blocks=sum(c["blocks"] for r in z["trials"] for c in r["counts"])
        + sum(c["blocks"] for c in z["work"]),
    )
    save(name + "_fit.json", z)
    save(name + "_graph.json", info)
    print(name, z["plan"], z["n"], z["probes"], seconds, flush=True)
    return info, seconds


def finalists():
    z = json.loads((WORK / "prefix_fit.json").read_text())
    best = sorted(
        z["trials"],
        key=lambda t: (-t["utility"], sum(e["op"] != "Read" for e in t["plan"])),
    )[:8]
    check = [
        (sample(p, k), y == 1)
        for p, s in map(
            unpack, (ARCH / "roots.txt").read_text().splitlines()[9216:10240]
        )
        for k, y in enumerate(s)
        if y != -2
    ]
    return fit(
        "deep",
        [sum(data(), []), check, []],
        True,
        finalists=[t["plan"] for t in best],
        parent=z["pin"],
    )
