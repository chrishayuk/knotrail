from harness import *
import algebra_study, consumers, inheritance, dimensions

print(WORK, flush=True)
times = {}


def stage(name, f):
    t = time.perf_counter()
    z = f()
    save(name, z)
    times[name] = time.perf_counter() - t
    return z


a = stage("arithmetic", algebra_study.study)
stage("values", lambda: dimensions.profile(a))
stage("maths", inheritance.run)
stage("game", consumers.game)
stage("lexical", consumers.lexical)
save("timing", dict(phases=times, processes=stats))
manifest = ROOT / "deterministic.json"
if manifest.exists():
    expected = json.loads(manifest.read_text())
    for name, h in expected.items():
        assert hashlib.sha256((WORK / name).read_bytes()).hexdigest() == h, name
    print("Verified", len(expected), "result files")
print(times)
