"""Training and unlabeled prediction are different processes. This runner scores only."""

import hashlib, json, os, subprocess, sys, time, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent
WORK = Path(os.environ.get("WORK") or tempfile.mkdtemp(prefix="strategy-"))
EXE = Path(os.environ["CARGO_TARGET_DIR"]) / "release/strategy"
sys.path[:0] = [str(ROOT.parent), str(ROOT.parents[1] / "explain")]
from lemma import freeze

stats = []


def digest(x):
    return hashlib.sha256(
        json.dumps(x, separators=(",", ":"), sort_keys=True).encode()
    ).hexdigest()


def save(name, data):
    (WORK / (name + ".json")).write_text(
        json.dumps(data, indent=2, sort_keys=True) + "\n"
    )


def fit(name, x, y, actions, origins, depth=4, prior=None, scope=None):
    db = WORK / (name + ".db")
    sources = scope if isinstance(scope, list) else [scope]
    request = dict(
        x=x, y=y, actions=actions, origins=origins, depth=depth, sources=sources
    )
    receipt = digest([scope, request])
    t = time.perf_counter()
    r = json.loads(
        subprocess.check_output(
            [EXE, "fit", db] + ([prior["pin"]] if prior else []),
            input=json.dumps(dict(request, receipt=receipt)).encode(),
        )
    )
    stats.append((name, "fit", time.perf_counter() - t))
    return dict(
        name=name,
        receipt=receipt,
        scope=scope,
        origin_digest=digest(sorted(set(origins))),
        disk=db.stat().st_size,
        **r
    )


def evaluate(m, x, historical=False):
    db = WORK / (m["name"] + ".db")
    cmd = [EXE, "history" if historical else "read", db, m["pin"]]
    t = time.perf_counter()
    z = json.loads(subprocess.check_output(cmd, input=json.dumps(x).encode()))
    stats.append((m["name"], "read", time.perf_counter() - t))
    assert z["tree"] == m["tree"]
    assert digest(z["origins"]) == m["origin_digest"]
    assert z["sources"] == (
        m["scope"] if isinstance(m["scope"], list) else [m["scope"]]
    )
    assert z["receipt"] == m["receipt"]

    # Independently walk the serialized cold decision tree.
    def predict(v):
        a = m["tree"]
        while "Test" in a:
            j, k, l, r = a["Test"]
            a = l if v[j] == k else r
        return a["Plan"]

    assert z["plans"] == list(map(predict, x))
    return list(map(freeze, z["plans"])), z["tests"]


def stale(m):
    p = subprocess.run(
        [EXE, "read", WORK / (m["name"] + ".db"), m["pin"]],
        input=b"[]",
        capture_output=True,
    )
    assert p.returncode and b"stale" in p.stderr
