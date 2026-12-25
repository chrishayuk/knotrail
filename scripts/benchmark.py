"""Run one fresh grid process per size. Run after building the release example."""
import json
import os
import platform
from pathlib import Path
import subprocess
import sys

if sys.platform not in ("darwin", "linux"):
    raise SystemExit("Peak RSS units supported on macOS and Linux")
exe = Path(__file__).resolve().parents[1] / "target/release/examples/grid"
for size in ("1000", "10000", "100000"):
    with subprocess.Popen([exe, size], stdout=subprocess.PIPE, text=True) as proc:
        row = proc.stdout.read()
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        if proc.returncode:
            raise SystemExit(proc.returncode)
    fields = dict(pair.split("=", 1) for pair in row.split())
    if fields["nodes"] != size:
        raise SystemExit("incomplete result")
    print(json.dumps(dict(fields, system=platform.system(), arch=platform.machine(),
                          rss_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024))))
