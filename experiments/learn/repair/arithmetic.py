"""Search over primitive rewrites, lemma intermediates, and checked alternatives."""

from collections import deque
from itertools import product
from pathlib import Path
import sys, json, os, subprocess, shutil

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "explain"))
from lemma import freeze, apply, verify, match, subst, leaves
from proofs import emit
from search import moves


def checked(tree, x):
    if isinstance(tree, str):
        return x[tree], 0
    a, c = checked(tree[1], x)
    if a is None:
        return None, c
    b, d = checked(tree[2], x)
    if b is None:
        return None, c + d
    z = a + b if tree[0] == "+" else a * b
    return (z if -128 <= z <= 127 else None), c + d + 1


def env(v):
    return dict(zip("abcd", v, strict=True))


def reference(v):
    a, b, c, d = v
    n = a * b * (c + d)
    return n if -128 <= n <= 127 else None


def run(terms, v):
    cost = 0
    x = env(v)
    for t in terms:
        z, w = checked(t, x)
        cost += w
        if z is not None:
            return z, cost
    return None, cost


def measure(terms, rows):
    failed = solved = out = work = peak = 0
    witness = None
    for v in rows:
        target = reference(v)
        z, n = run(terms, v)
        work += n
        peak = max(n, peak)
        if target is None:
            assert z is None
            out += 1
        elif z is None:
            failed += 1
            if witness is None:
                witness = v
        else:
            assert z == target
            solved += 1
    return dict(
        solved=solved,
        failed=failed,
        out_of_range=out,
        ops=work,
        peak=peak,
        first=witness,
    )


def bfs(root, depth, smart):
    q = deque([(root, [])])
    seen = {root}
    while q:
        a, path = q.popleft()
        if len(path) >= depth:
            continue
        options = moves(a)
        if smart:
            options = sorted(options, key=lambda m: (len(leaves(m[2])), m[0] != 1))
        for r, p, t in options:
            if t in seen:
                continue
            seen.add(t)
            trace = path + [dict(rule=r, path=list(p))]
            q.append((t, trace))
            yield trace


def solve(root, pool, rows, prior=(), limit=256):
    # Propose an equivalent retry after the old evaluation refuses.
    # In-range failures on the entire finite domain supply counterexamples.
    examples = []
    checks = work = evals = tried = steps = 0
    keep = [root] + list(prior)
    for path in pool:
        if tried >= limit:
            break
        t = apply(root, path)
        assert verify(root, t, path)
        steps += len(path)
        tried += 1
        for v in examples:
            z, n = run([t], v)
            work += n
            evals += 1
            if z is None:
                break
        else:
            checks += 1
            for v in rows:
                z, n = run(keep + [t], v)
                work += n
                evals += 1
                if z != reference(v):
                    assert z is None
                    examples.append(v)
                    break
            else:
                return dict(
                    solution=path,
                    attempts=tried,
                    full_checks=checks,
                    primitive_steps=steps,
                    examples=examples,
                    ops=work,
                    evals=evals,
                )
    return dict(
        solution=None,
        attempts=tried,
        full_checks=checks,
        primitive_steps=steps,
        examples=examples,
        ops=work,
        evals=evals,
    )


def surface(d, signs):
    return list(product(d, d, signs, d))


def setup(d, signed):
    archive = Path(
        os.environ.get(
            "EXPLAIN",
            Path.home()
            / "chris-source/knotrail-learn-qualification/LEARN-INVENT-EXPLAIN-001-016",
        )
    )
    shutil.copyfile(archive / "study.db", d / "reason.db")

    def history():
        return json.loads(
            subprocess.check_output(
                [archive / "bin/learn-explain", "history", d / "reason.db"]
            )
        )

    law = history()
    assert law == json.loads(Path("../explain/results/first.json").read_text())
    l, r = freeze(law["left"]), freeze(law["right"])
    assert verify(l, r, law["steps"])
    root = ("+", ("*", ("*", "a", "b"), "c"), ("*", ("*", "a", "b"), "d"))
    bind = {}
    assert match(l, root, bind) and subst(r, bind) == apply(root, law["steps"])
    bad = ("+", root[1], ("*", ("*", "b", "a"), "d"))
    assert not match(l, bad, {})
    steps = law["steps"]
    prefixes = [steps[:n] for n in range(len(steps), 0, -1)]
    # Distinct signs are projected from predictions. Repeated inputs are kept
    # in the separate end-to-end assessment, not passed off as independent.
    signs = sorted({v for v, _ in signed["answers"]})
    assert signs == [-1, 1]
    small = (-16, -8, -1, 0, 1, 8, 16)
    panels = [
        surface(values, signs)
        for values in [small, (-128, *small, 127), range(-30, 31)]
    ]
    searches = dict(
        lemma_only=solve(root, [steps], panels[0]),
        lemma_prefix=solve(root, prefixes, panels[0]),
        fresh=solve(root, bfs(root, 3, False), panels[0]),
        factoring=solve(root, bfs(root, 3, True), panels[0]),
    )
    source = searches["lemma_prefix"]["solution"]
    assert source and source != steps
    t = apply(root, source)
    extension = solve(root, bfs(root, 4, True), panels[1], [t])
    trace = extension["solution"]
    assert trace
    u = apply(root, trace)
    assert history() == law
    # A sequence-only control receives the same recovered operations, without
    # metavariable binding. Inapplicable moves still need to fail validation.
    ordered = [dict(path=s["path"], rule=s["rule"]) for s in steps]
    searches["remembered"] = solve(
        root, [ordered[:j] for j in range(4, 0, -1)], panels[0]
    )
    searches["extension"] = extension
    searches["wider_direct"] = solve(root, bfs(root, 4, True), panels[1])
    searches["wider_prefix_only"] = solve(root, prefixes, panels[1])
    searches["wider_from_fresh"] = solve(
        root,
        bfs(root, 4, True),
        panels[1],
        [apply(root, searches["factoring"]["solution"])],
    )
    producer = signed["producer"]["parent"]
    request = dict(
        lemma=law["pin"],
        signed=producer,
        arms=[
            dict(term=root, trace=[], counterexample=[]),
            dict(
                term=t,
                trace=source,
                counterexample=searches["lemma_only"]["examples"][0],
            ),
            dict(term=u, trace=trace, counterexample=extension["examples"][0]),
        ],
    )

    def native(cmd, pin=producer, error=None):
        r = subprocess.run(
            [
                Path(os.environ["CARGO_TARGET_DIR"]) / "release/arithmetic",
                cmd,
                d / "reason.db",
                pin,
            ],
            input=json.dumps(request) if cmd == "write" else "",
            text=True,
            capture_output=True,
        )
        if error:
            assert r.returncode and error in r.stderr, r.stderr
        else:
            assert not r.returncode, r.stderr
            return r.stdout.strip() if cmd == "write" else json.loads(r.stdout)

    rev = native("write")
    read = native("read")
    assert (
        read["arms"] == json.loads(json.dumps(request["arms"])) and rev == read["pin"]
    )
    native("cut", error="missing proof")
    native("read", "0" * 64, error="stale producer")
    assert read == native("read") and history() == law
    terms = []
    lean = "import Init\n\n"
    for i, arm in enumerate(read["arms"]):
        z = freeze(arm["term"])
        tr = arm["trace"]
        assert verify(root, z, tr)
        if i:
            witness = arm["counterexample"]
            assert run(terms, witness)[0] is None
            assert run([z], witness)[0] == reference(witness) != None
            lean += emit("retry" + str(i), root, z, tr) + "\n"
        terms.append(z)
    lean += """
def byte (n : Int) : Option Int :=
  if -128 ≤ n ∧ n ≤ 127 then some n else none

def initial (a b c d : Int) : Option Int := do
  let ab ← byte (a*b)
  let left ← byte (ab*c)
  let right ← byte (ab*d)
  byte (left+right)

def checkOne (a b c d : Int) : Option Int := do
  let dc ← byte (d+c)
  let bdc ← byte (b*dc)
  byte (a*bdc)

def checkTwo (a b c d : Int) : Option Int := do
  let cd ← byte (c+d)
  let cda ← byte (cd*a)
  byte (cda*b)

theorem overflowWitness :
    initial 1 (-16) 1 (-8) = none ∧
    checkOne 1 (-16) 1 (-8) = some 112 := by decide

theorem boundaryWitness :
    initial (-1) (-128) (-1) 0 = none ∧
    checkOne (-1) (-128) (-1) 0 = none ∧
    checkTwo (-1) (-128) (-1) 0 = some (-128) := by decide

#print axioms overflowWitness
#print axioms boundaryWitness
"""
    # Tie the two explicit operation trees in the concrete witnesses to the export.
    assert t == ("*", "a", ("*", "b", ("+", "d", "c"))) and u == (
        "*",
        ("*", ("+", "c", "d"), "a"),
        "b",
    )
    proof = d / "Repair.lean"
    proof.write_text(lean)

    def check(path):
        return subprocess.run(
            [os.environ["LEAN"], path], capture_output=True, text=True
        )

    result = check(proof)
    assert not result.returncode, result.stdout + result.stderr
    (d / "lean.txt").write_text(result.stdout)
    altered = d / "Wrong.lean"
    altered.write_text(lean.replace("some 112", "some 113"))
    assert check(altered).returncode
    variants = dict(
        old=[root],
        whole=[root, apply(root, steps)],
        prefix=[root, t],
        new=[root, t, u],
        replacement=[t],
        reversed=[u, t, root],
    )
    panelscores = [
        {name: measure(seq, rows) for name, seq in variants.items()} for rows in panels
    ]
    # Every output goes through the operand slot in each of these boundary cases.
    end_to_end = {
        name: measure(
            seq,
            [
                (a, b, c, w)
                for c, _ in signed["answers"]
                for a, b, w in ((1, -16, -8), (-1, -128, 0), (16, 16, 1), (1, 1, 0))
            ],
        )
        for name, seq in variants.items()
    }
    batch = [
        [a, b, c, w]
        for c, _ in signed["answers"]
        for a, b, w in ((1, -16, -8), (-1, -128, 0), (16, 16, 1), (1, 1, 0))
    ]
    exe = Path(os.environ["CARGO_TARGET_DIR"]) / "release/arithmetic"
    payload = json.dumps(batch).encode()
    predicted = json.loads(
        subprocess.check_output(
            [exe, "batch", d / "reason.db", producer], input=payload
        )
    )
    assert predicted == [list(run(terms, x)) for x in batch]
    full = native("full")
    removed = []
    for i in range(3):
        outcome = json.loads(
            subprocess.check_output([exe, "without", d / "reason.db", producer, str(i)])
        )
        assert outcome["pin"] == rev
        removed.append(outcome["check"])
    assert native("full") == full
    full["without"] = removed
    assert full["pin"] == rev and full["arms"] == read["arms"]
    assert full["check"]["first_miss"] is None
    assert searches["remembered"] == searches["lemma_prefix"]
    assert searches["wider_direct"]["solution"] is None
    first_fresh = apply(root, searches["factoring"]["solution"])
    second_fresh = apply(root, searches["wider_from_fresh"]["solution"])
    # Only the operands of a checked sum commute on the first retry. Both
    # operands are already Int8 values, with no evaluation side effects.
    assert first_fresh == ("*", "a", ("*", "b", ("+", "c", "d"))) and second_fresh == u
    return dict(
        producer=producer,
        searches=searches,
        law=law["pin"],
        panels=panelscores,
        joined=end_to_end,
        native=full,
    )


def crosscheck(native):
    control = json.loads(
        subprocess.check_output(
            [Path(os.environ["CARGO_TARGET_DIR"]) / "release/reference"]
        )
    )
    record = native["check"]
    hist = control["support_bits"]
    assert (
        record["representable"] == control["valid"]
        and record["domain"] == control["outside"] + control["valid"]
    )
    assert record["first_success"] == [sum(hist[1::2]), hist[2] + hist[6], hist[4]]
    assert record["ops"] == control["result_ops"]
    assert record["success_at_cost"][:12] == control["success_at_cost"] and not any(
        record["success_at_cost"][12:]
    )
    assert sum(record["first_success"]) == record["representable"]
    for i, drop in enumerate(native["without"]):
        assert drop["representable"] - sum(drop["first_success"]) == hist[1 << i]
    return control
