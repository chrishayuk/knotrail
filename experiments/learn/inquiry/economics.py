"""Machine-dependent illustrative costs. No acceptance thresholds."""

import json
import platform
import resource
import statistics
import sys
import tempfile
import time
from pathlib import Path
from discovery import features
from investigate import BIN, ask, advance, compile_index, mask, indexed, cold, worker
import hashlib


def median(fn, n):
    samples = []
    for _ in range(n):
        start = time.perf_counter_ns()
        fn()
        samples.append(time.perf_counter_ns() - start)
    return round(statistics.median(samples) / 1e6, 4)


_, rows, _ = features()
panel = dict(rows=rows, costs=[1] * 64, observations=[[0, 0]], budget=32)
idx = compile_index(panel)


def execute(use_worker):
    traces = []
    for t in [r for r in rows if r[0] == 0]:
        p = panel
        ids = mask(p, idx)
        path = []
        while True:
            if use_worker:
                q = ask(p)["next"]
            else:
                q = indexed(ids, idx, p["costs"], p["budget"])
            if q is None:
                break
            ids &= idx[q][t[q]]
            p = advance(p, q, t[q])
            path.append(q)
        assert ids.bit_count() == 1
        traces.append(path)
    return traces


traces = execute(True)
assert traces == execute(False)
report = dict(
    host=platform.system(),
    arch=platform.machine(),
    python=platform.python_version(),
    worker=hashlib.sha256((BIN / "investigate").read_bytes()).hexdigest(),
    rows=len(rows),
    worlds=len(traces),
    queries=sum(map(len, traces)),
    matrix_ms=median(features, 17),
    index_ms=median(lambda: compile_index(panel), 17),
    bitset_ms=median(lambda: execute(False), 5),
    jsonl_worker_ms=median(lambda: execute(True), 5),
    packed_incidence_bytes=sum(
        (v.bit_length() + 7) // 8 for col in idx for v in col.values()
    ),
)
worker.stdin.close()
assert worker.wait() == 0
report["peak_worker_rss_bytes"] = resource.getrusage(
    resource.RUSAGE_CHILDREN
).ru_maxrss * (1 if sys.platform == "darwin" else 1024)


def cpu():
    return time.process_time() + sum(resource.getrusage(resource.RUSAGE_CHILDREN)[:2])


with tempfile.TemporaryDirectory() as d:
    db = Path(d) / "db"
    truth = next(t for t in rows if t[0] == 0)
    start = cpu()
    r = cold(db, "fit", panel=panel)
    report["fit_bytes"] = db.stat().st_size
    count = 0
    while r["next"] is not None:
        q = r["next"]
        r = cold(db, "append", pin=r["pin"], observation=[q, truth[q]])
        count += 1
    report.update(
        cold_appends=count,
        history_bytes=db.stat().st_size,
        fit_and_cold_append_cpu_ms=round(1000 * (cpu() - start), 3),
        cold_read_ms=median(lambda: cold(db, "read", pin=r["pin"]), 7),
    )
print(json.dumps(report, indent=2))
