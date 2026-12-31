from evaluate import *
import concordance, independent, consumers

assert __debug__
times = {}


def run(key, fn):
    t = time.perf_counter()
    fn()
    times[key] = time.perf_counter() - t


def train():
    a = list(range(42))
    random.Random(3016).shuffle(a)
    fit("grid", data())
    fit("scramble", data(a))
    fit("prefix", data(), True)
    finalists()


def report():
    for k in ["grid", "prefix", "deep", "scramble"]:
        z = load(k + "_fit")
        print(k, z["plan"], z["probes"], z["blocks"], flush=True)
    d = load("evaluation")
    assert d["prior"]["scores"]["absolute"]["gains"] == 67
    assert (
        d["new"]["scores"]["deep"]["actions"]
        == d["new"]["scores"]["supplied"]["actions"]
    )
    assert d["prior"]["scores"]["deep"]["gains"] == 242
    assert d["defence"]["unique"] == 130
    assert (
        d["long"]["scores"]["deep"]["missed"]
        == d["wide"]["scores"]["deep"]["missed"]
        == 0
    )
    assert load("consumers")["opponent"]["errors"] == 0
    times["storage"] = {p.stem: p.stat().st_size for p in WORK.glob("*.db")}
    save("cost.json", times)
    for f in sorted(WORK.glob("*.json")):
        if f.stem in ("nominations", "history", "controls", "cost"):
            continue
        target = ROOT / "results" / f.name
        if target.exists():
            assert target.read_bytes() == f.read_bytes(), f.name
        print(f.name, hashlib.sha256(f.read_bytes()).hexdigest())


if __name__ == "__main__":
    run("search", train)
    run("verification", qualify_games)
    run("historical", concordance.run)
    run("game", independent.run)
    run("transfer", consumers.run)
    report()
