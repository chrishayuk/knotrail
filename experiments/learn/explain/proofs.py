"""Produce explicit Lean terms per instruction, including the recovered two-call path."""

import json, sys, subprocess
from pathlib import Path
from lemma import example, verify, train, stage2, freeze, node, plug, leaves, apply


def fmt(t):
    return t if isinstance(t, str) else f"({fmt(t[1])} {t[0]} {fmt(t[2])})"


def emit(name, l, r, steps):
    assert verify(l, r, steps)
    variables = " ".join(sorted(set(leaves(l))))
    lines = [
        f"theorem {name} ({variables} : Int) : {fmt(l)} = {fmt(r)} := by",
        "  calc",
    ]
    current = l
    for st in steps:
        path = st["path"]
        target = node(current, path)
        nxt = apply(current, [st])
        op = "add" if target[0] == "+" else "mul"
        rule = st["rule"]
        law = [
            "Int." + op + "_comm",
            "Int." + op + "_assoc",
            "Int." + op + "_assoc",
            "Int.mul_add",
            "Int.mul_add",
        ][rule]
        at = node(nxt, path) if rule in [2, 4] else target
        if rule == 0:
            args = at[1:]
        elif rule in (1, 2):
            args = at[1][1:] + (at[2],)
        else:
            args = (at[1],) + at[2][1:]
        proof = "(" + law + " " + " ".join(map(fmt, args)) + ")"
        if rule in [2, 4]:
            proof += ".symm"
        if path:
            proof = f'congrArg (fun focus : Int => {fmt(plug(current,path,"focus"))}) {proof}'
        lines.append(
            f'    {fmt(current) if current==l else "_"} = {fmt(nxt)} := {proof}'
        )
        current = nxt
    lines.extend([f"#print axioms {name}", ""])
    return "\n".join(lines)


def main(d, worker):
    def call(mode, arg=None):
        p = subprocess.run(
            [worker, mode, d / "study.db"],
            input=json.dumps(arg),
            capture_output=True,
            text=True,
        )
        if mode == "cut":
            assert p.returncode and "withdrawn lemma" in p.stderr
            return
        if p.returncode:
            raise RuntimeError(p.stderr)
        return p.stdout

    law = train()
    g = json.loads(Path(d / "guard.json").read_text())
    pin = call("fit", dict(law=law, guard=g)).strip()
    cold = call("read")
    first = json.loads(cold)
    assert first["pin"] == pin
    assert all(item["clause"] == g[k]["clause"] for k, item in first["guards"].items())
    (d / "clauses.json").write_text(json.dumps(first["guards"]))
    (d / "mining.json").write_text(json.dumps(law, indent=2) + "\n")
    second = stage2(first)
    h = call("append", dict(law=second)).strip()
    result = call("read")
    derived = json.loads(result)
    assert h == derived["pin"] and derived["steps"] == second["steps"]
    call("cut")
    assert result == call("read") and cold == call("history")
    (d / "first.json").write_text(cold)
    (d / "second.json").write_text(result)
    s = "import Init\n\n"
    s += emit(
        "original",
        *example("x", "y"),
        json.loads(
            Path(
                Path(__file__).resolve().parents[1] / "preserve/evidence/proof.json"
            ).read_text()
        ),
    )
    for proof, name in [(first, "learned"), (derived, "composed")]:
        s += "\n" + emit(
            name, freeze(proof["left"]), freeze(proof["right"]), proof["steps"]
        )
    s += """\n-- Composition using the acquired lemma itself, in two distinct positions.
theorem reuse (a b c d e f g h : Int) :
  ((a*b)*c+(a*b)*d)+((e*f)*g+(e*f)*h) =
  a*(b*d+b*c) + e*(f*h+f*g) := by
  exact Eq.trans
    (congrArg (fun x : Int => x + ((e*f)*g+(e*f)*h)) (learned a b c d))
    (congrArg (fun y : Int => a*(b*d+b*c) + y) (learned e f g h))
#print axioms reuse
"""
    (d / "Explain.lean").write_text(s)
    (d / "Broken.lean").write_text(s.replace("learned e f g h", "learned e f h g"))
    print(
        json.dumps(
            dict(uses=derived["uses"], tests=second["tests"], cold=True, cut=True)
        )
    )


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2])
