"""Independent emitted-program evaluator, exhaustive relational check and ablations."""

import json, sys, subprocess, os, itertools
from pathlib import Path
from collections import Counter
from functools import cache

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "preserve"))
from finite import BASE, pool, domain


def play(p, x):
    path = []
    active = False
    mask = 0
    i = 0
    for t in range(64):
        v = (x >> t) & 1
        if i < 7 and t == p[i]:
            path.append((t, i, v))
            i = 2 * i + 1 + v
            active = v
        elif active:
            if v:
                mask |= 1 << (t % 2)
            active = v
    return mask, path


def witness():
    # start 12, no cyclic exclusions. Earlier bits are impossible.
    compile, _, _, joint, size = domain(12, False)
    base = compile(BASE)[0]
    rows = []
    for q in pool():
        cases = joint(base, compile(q)[0])
        _, _, bits, expected, actual = next(item for item in cases if any(item[0][:2]))
        m, old = play(BASE, bits)
        n, new = play(q, bits)
        assert (m, n) == (expected, actual) and (m != 0 and n == 0 or m == 3 and n != 3)
        first = next(a[1] for a, b in zip(old, new) if a != b)
        slots = [i for i in range(7) if BASE[i] != q[i]]
        repairs = []
        for k in (1, 2):
            for restore in itertools.combinations(slots, k):
                r = [BASE[i] if i in restore else q[i] for i in range(7)]
                if any(t <= r[(i - 1) // 2] for i, t in enumerate(r) if i):
                    continue
                if play(r, bits)[0] & m == m:
                    repairs.append(restore)
            if repairs:
                break
        assert repairs
        rows.append(
            dict(
                q=q,
                tape=bits,
                reference=old,
                modified=new,
                old=m,
                new=n,
                first=first,
                minimal=repairs,
            )
        )
    assert len(rows) == 455
    return dict(
        n=len(rows),
        nodes=size(),
        single=sum(len(r["minimal"][0]) == 1 for r in rows),
        first_sufficient=sum((r["first"],) in r["minimal"] for r in rows),
        rows=rows,
    )


# Independent verifier advances only the exactly coupled reachable states.
def step(state, t, b, p, q, g):
    history, live, earned, paid = state
    if len(history) < 2:
        index = 0 if not history else 1 + history[0]
        read = t == p[index]
        if read:
            history += (b,)
    else:
        a, c = history
        j = 3 + 2 * a + c
        truth = [
            False,
            True,
            not a,
            a,
            not c,
            c,
            not earned & 1,
            earned & 1,
            not earned & 2,
            earned & 2,
            not live,
            live,
        ]
        read = (
            t == p[j]
            if p[j] == q[j]
            else (t == p[j] and truth[g[0]]) or (t == q[j] and truth[g[1]])
        )
    success = bool(live and b and not read)
    return (
        history,
        b if read or live else 0,
        earned | (success << (t % 2)),
        paid + int(bool(read)),
    ), success


@cache
def verify(p, q, g, cap):
    start = ((), 0, 0, 0)
    states = {(start, start)}
    work = 0
    for t in range(64):
        new = set()
        for ref, edited in states:
            for bit in range(2):
                a, u = step(ref, t, bit, p, p, (1, 1))
                b, v = step(edited, t, bit, p, q, g)
                work += 1
                assert (not u or v) and b[3] <= cap and (a[2] & ~b[2]) == 0
                new.add((a, b))
        states = new
    s = start
    for t in range(64):
        s, _ = step(s, t, int(q[3] <= t < q[3] + 3), p, q, g)
    assert s[2] == 3
    return work


def audit(work):
    exe = Path(os.environ["CARGO_TARGET_DIR"]) / "release/learn-repair"
    qs = [
        row["q"]
        for row in json.loads(Path("../preserve/evidence/report.json").read_text())[
            "beneficial"
        ]
    ]

    def call(cmd, data):
        x = subprocess.run(
            [exe, cmd, work / "policy.db"],
            input=json.dumps(data),
            text=True,
            capture_output=True,
        )
        if cmd == "cut":
            assert x.returncode != 0 and "missing guard" in x.stderr
        else:
            assert x.returncode == 0, x.stderr
            return x.stdout.strip()

    pin = call("fit", [BASE, qs[0]])
    result = call("read", qs)
    call("cut", qs)
    assert result == call("read", qs)
    out = json.loads(result)
    assert pin == out["pin"]
    totals = {}

    # Independently replay each stored search counterexample, including
    # candidates rejected due to an excessive number of purchases.
    def failed(p, q, cap, rule, x):
        left = right = ((), 0, 0, 0)
        for t in range(64):
            bit = x >> t & 1
            left, u = step(left, t, bit, p, p, (1, 1))
            right, v = step(right, t, bit, p, q, rule)
            if (u and not v) or right[3] > cap:
                return True
        return bool(left[2] & ~right[2])

    replayed = set()
    for row in out["trials"] + [out["adjacent"]]:
        p, q = tuple(row["base"]), tuple(row["change"])
        for result in row.values():
            if not isinstance(result, dict):
                continue
            for pair, bits in result["refuted"]:
                g = tuple(pair[::-1] if row["swapped"] else pair)
                witness = (p, q, row["cap"], g, bits)
                if witness not in replayed:
                    assert failed(*witness)
                    replayed.add(witness)
    out["replayed"] = len(replayed)
    for row in out["trials"]:
        p, q = tuple(row["base"]), tuple(row["change"])
        cap = row["cap"]
        assert play(q, 7 << q[3])[0] == play(p, 7 << p[3])[0] == 3
        assert play(p, 7 << q[3])[0] == play(q, 7 << p[3])[0] == 0
        for method in [
            "enumeration",
            "cegis",
            "raw_order",
            "role_order",
            "inherited",
            "fast_fresh",
        ]:
            r = row[method]
            if r["solution"] is not None:
                guards = tuple(r["solution"])
                if row["swapped"]:
                    guards = guards[::-1]
                verify(p, q, guards, cap)
            assert bool(r["solution"]) == (cap == 4)
            group = "source" if q == tuple(qs[0]) else "transfer"
            stats = totals.setdefault(f"{group}_{cap}_{method}", Counter())
            stats.update(
                {k: r[k] for k in ("proposed", "verifications", "ticks", "transitions")}
            )
            stats.update(tasks=1, solved=int(bool(r["solution"])))
    # Two locally safe, inactive-only insertions on distinct ticks. Blank tape forces both.
    audit_count = sum(
        verify(*args)
        for args in [
            (tuple(BASE), tuple(qs[0]), (1, 10), 4),
            (tuple(BASE), tuple(qs[0][:3] + [56] + qs[0][4:]), (1, 10), 4),
        ]
    )
    out.update(
        totals=totals,
        composition=dict(
            left=52,
            right=56,
            individual_work=audit_count,
            blank_paid=sorted(set([*BASE[:2], BASE[3], 52, 56])),
        ),
    )
    assert len(out["composition"]["blank_paid"]) > 4
    return out


def followup(a):
    row = a["adjacent"]
    assert row["inherited"]["solution"] is None
    p, q = tuple(row["base"]), tuple(row["change"])
    _, bits = row["inherited"]["refuted"][0]
    assert bits == (3 << 36)
    assert row["role_order"]["solution"] == [1, 10]
    n = verify(p, q, tuple(row["role_order"]["solution"]), 4)

    # Two actual replays on the same input tape, not just a failed search.
    def uses(g):
        s = ((), 0, 0, 0)
        out = []
        for t in range(64):
            s, v = step(s, t, (bits >> t) & 1, p, q, g)
            if v:
                out.append(t)
        return out

    obs = [uses(g) for g in ([1, 0], a["repair"], row["role_order"]["solution"])]
    assert obs == [[37], [], [37]]
    # Both edits operate on the same funded read stream.
    left, right = 52, 56
    co = [BASE[0], BASE[1], BASE[3]]

    def paid(x, insert):
        live = False
        paid = []
        mask = 0
        for t in range(64):
            bit = x >> t & 1
            if t in co or (t in insert and not live):
                paid.append(t)
                live = bit
            elif live:
                live = bit
                if bit:
                    mask |= 1 << (t % 2)
        return paid

    assert all(len(paid(0, extra)) == 4 for extra in ([left], [right]))
    assert paid(0, [left, right]) == a["composition"]["blank_paid"]
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "explain"))
    import product

    scope = json.loads(Path("../explain/results/product.json").read_text())["arms"]
    assert a["repair"] == [1, 6]
    for name, g in [
        ("incomplete", (-1, -1, -1, 0, -1, -1)),
        ("chosen4", (-1, -1, 0, -1, -1, -1)),
    ]:
        assert [product.exact(b, "extend", g) for b in range(3)] == scope[name]["banks"]
    return dict(
        recheck_transitions=n,
        successful_uses=obs,
        source_assessment={k: scope[k] for k in ["original", "incomplete", "chosen4"]},
    )
