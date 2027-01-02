"""Synthetic published history resource measurements. Released Core, alpha Learn."""

from pathlib import Path
import json, tempfile, os, sys, time, subprocess


def run(*args):
    start = time.monotonic()
    p = subprocess.Popen(list(map(str, args)), stdout=subprocess.PIPE)
    _, status, r = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(status)
    assert p.returncode == 0
    return dict(
        stdout=p.stdout.read().decode().splitlines(),
        rss_bytes=r.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
        cpu=r.ru_utime + r.ru_stime,
        wall=time.monotonic() - start,
    )


out = []
for n in (1000, 10000, 100000):
    pins = set()
    for rep in range(3):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "test.db"
            start = run(sys.argv[1], "create", p, "game", n, 1000)
            read = run(sys.argv[1], "read", p, "game", 3)
            pins.add(start["stdout"][0].split()[-2])
            out.append(dict(decisions=n, create=start, read=read))
    assert len(pins) == 1
print(json.dumps(out, indent=2))
