import study, game, objectives, transfer, controls, transport
from study import WORK, save, time, hashlib, json, ROOT

assert __debug__
times = {}
for func in (
    study.frozen_input,
    game.stage,
    objectives.run,
    transfer.maths,
    transfer.lexical,
    transport.run,
    controls.run,
):
    start = time.perf_counter()
    func()
    times[func.__module__ + "." + func.__name__] = time.perf_counter() - start
times.update(json.loads((WORK / "graph-cost.json").read_text()))
times["sizes"] = {p.name: p.stat().st_size for p in WORK.glob("*.db")}
save("cost.json", times)
for k in [
    "assess",
    "nominations",
    "game",
    "history",
    "objectives",
    "maths",
    "lexical",
    "controls",
    "transport",
]:
    file = k + ".json"
    expected = ROOT / "results" / file
    data = (WORK / file).read_bytes()
    if expected.exists():
        assert data == expected.read_bytes(), file
    print(file, hashlib.sha256(data).hexdigest())
print(times)
