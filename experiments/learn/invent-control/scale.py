"""Fresh processes, same generated graph, no refitting the consumer."""

import tempfile, json, os, subprocess, sys, platform
from pathlib import Path


def run(op, db, n, b):
    p = subprocess.Popen([sys.argv[1], op, db, str(n), str(b)], stdout=subprocess.PIPE)
    _, status, r = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(status)
    assert not status
    return dict(
        **json.loads(p.stdout.read()),
        rss=r.ru_maxrss * (1 if platform.system() == "Darwin" else 1024),
        cpu=r.ru_stime + r.ru_utime
    )


out = []
for n in [10000, 100000]:
    state = None
    for j in range(3):
        for b in [300000, 10000] if j != 1 else [10000, 300000]:
            with tempfile.TemporaryDirectory() as d:
                db = Path(d) / "model.db"
                fit = run("fit", db, n, b)
                size = sum(f.stat().st_size for f in Path(d).rglob("*") if f.is_file())
                cold = run("read", db, n, b)
                assert not state or state == cold["state"]
                state = cold["state"]
                out.append(dict(stories=n, batch=b, fit=fit, cold=cold, size=size))
                print(
                    n,
                    b,
                    size,
                    fit["rss"],
                    cold["repo_load_graph_scan_restore"],
                    file=sys.stderr,
                )
print(json.dumps(out, indent=2))
