"""Generate hidden worlds, invoke the Rust worker, verify the historical reference."""

import json, random, sys, subprocess, os, resource, time
from pathlib import Path

sys.path.insert(0, "../control")
from campaign import stream

exe, folder = sys.argv[1], Path(sys.argv[2])
folder.mkdir(exist_ok=False)
costs = {}


def call(mode, path, request):
    start = time.perf_counter()
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    data = subprocess.check_output(
        [exe, mode, path], input=json.dumps(request), text=True
    )
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    costs.setdefault(path.name + "." + mode, []).append(
        [
            time.perf_counter() - start,
            after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime,
        ]
    )
    return json.loads(data)


def tape(seed, f, h=64):
    if h == 64 and f not in ("oscillating", "tail"):
        x = stream(seed, f)
        return [(x >> i) & 1 for i in range(64)]
    r = random.Random(seed)
    z = r.random()
    onset = (
        {
            "late": 44 + int(z * 16),
            "cycles": 12 + int(z * 25),
            "oscillating": 9 + int(z * 23),
            "tail": 53 + int(z * 9),
        }[f]
        * h
        // 64
    )
    period = 11 if f == "oscillating" else 16
    return [
        int(
            t >= onset
            and (
                f not in ("cycles", "oscillating") or (t - onset) % period < period // 2
            )
            and r.random() < 0.965
        )
        for t in range(h)
    ]


def bank(seed, n):
    return [
        [tape(seed + 1000 * k + i, f) for i in range(n)]
        for k, f in enumerate(["inside", "cycles", "late"])
    ]


source = json.load(open("original.json"))
rng = random.Random(1966)
arr = [tape(40000 + i, "late" if i % 2 else "absent") for i in range(128)]
rng.shuffle(arr)
fit = dict(
    source=source,
    train=bank(51000, 128),
    check=bank(61000, 256),
    external=[rng.randrange(64) for _ in range(32)],
)
results = {}
for arm, rows in [("dark", [[0] * 64 for _ in range(128)]), ("arrival", arr)]:
    results[arm] = {}
    for mode in ["none", "spot", "auto"]:
        path = folder / (arm + "-" + mode + ".db")
        res = call(mode, path, dict(**fit, arrival=rows))
        results[arm][mode] = res
        print(
            arm,
            mode,
            res["detection"]["positive"],
            res.get("qualification", {}).get("granted"),
        )
assert results["dark"]["none"] == results["arrival"]["none"]
a = results["arrival"]["auto"]
assert a["search"] == results["arrival"]["spot"]["search"]
for k, v in a["search"].items():
    if isinstance(v, dict) and "policy" in v:
        print(k, v["policy"], v["net"])
print("check", a["qualification"])
# Scorer starts only after the model is frozen.
controls = dict(
    unrestricted=a["search"]["unrestricted"]["policy"],
    single=a["search"]["best_single"]["policy"],
)
for k in ["free", "protected"]:
    if v := a["fixed"][k]:
        controls[k] = v["policy"]
controls["human"] = source["policy"].copy()
controls["human"][3] = 56
panels = {}
for h, b, fs in [
    (
        64,
        3,
        [
            "inside",
            "cycles",
            "late",
            "early",
            "absent",
            "beyond",
            "oscillating",
            "tail",
        ],
    ),
    (48, 3, ["cycles", "late"]),
    (80, 3, ["cycles", "late"]),
    (64, 2, ["cycles", "late"]),
    (64, 4, ["cycles", "late"]),
]:
    for f in fs:
        panels[f"{f}-{h}-{b}"] = dict(
            budget=b,
            rows=[tape(71000 + 1000 * len(panels) + i, f, h) for i in range(512)],
        )
for f in ["cycles", "late", "inside", "early", "beyond", "absent"]:
    panels["historical-" + f] = dict(
        budget=3, rows=[tape(31000 + i, f) for i in range(128)]
    )
request = dict(pin=a["head"], panels=panels, controls=controls)


def replay():
    return call("evaluate", folder / "arrival-auto.db", request)


out = replay()
assert out == replay()
past = json.load(open("../control/follow.json"))
for k, v in past["waiting"].items():
    z = out["panels"]["historical-" + k]
    for m, t in v.items():
        assert (
            z["original"]["total"][m] == t["original"]
            and z["human"]["total"][m] == t["edited"]
        )
for k, v in out["panels"].items():
    print(
        k,
        *(
            f'{n}={s["total"]["recovered"]}/{s["total"]["acquired"]}/{s["total"]["net"]}'
            for n, s in v.items()
            if n in ["original", "human", "proposal", "free", "protected"]
        ),
    )


def larger(start, n):
    return [
        [tape(start + 10000 * k + i, f) for i in range(n)]
        for k, f in enumerate(["inside", "cycles", "late"])
    ]


db = folder / "structure.db"
structure = call(
    "structure",
    db,
    dict(
        **{**fit, "train": larger(100000, 1024), "check": larger(200000, 2048)},
        arrival=arr,
    ),
)
hold = dict(
    pin=structure["head"],
    panels={
        f: dict(budget=3, rows=rows)
        for f, rows in zip(["inside", "cycles", "late"], larger(300000, 4096))
    },
    controls={"fixed": structure["simple"]["policy"]},
)
shadow = call("structural-test", db, hold)
assert shadow == call("structural-test", db, hold)
print(
    "redirect",
    structure["proposal"],
    structure["qualified_fit"],
    structure["permitted"],
    shadow["policy"],
)
for k, v in shadow["panels"].items():
    print(
        k,
        [
            (label, m["total"]["recovered"], m["total"]["acquired"], m["total"]["net"])
            for label, m in v.items()
        ],
    )
for name, x in [
    ("fit", results),
    ("test", out),
    ("timing", costs),
    ("structure", structure),
    ("redirect", shadow),
]:
    (folder / (name + ".json")).write_text(
        json.dumps(x, sort_keys=True, indent=2) + "\n"
    )
