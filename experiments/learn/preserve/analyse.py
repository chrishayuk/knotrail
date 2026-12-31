"""Construct the diagnostic population and labelled single-edit records."""

from finite import *
import sys, time
from collections import Counter

out = Path(sys.argv[1])
qs = sorted(pool(), key=lambda q: (sum(x != y for x, y in zip(q, BASE)), q))
assert len(qs) == len(set(qs)) == 455
(out / "policies.json").write_text(json.dumps(qs))
events = []
summary = Counter()
witness = []
inputs = []
results = []
start = time.process_time()
for cyclic in [False, True]:
    bank = [dict(q=q, counts=[0] * 6) for q in qs]
    for onset in range(12, 37):
        compile_tree, project, support, joint, size = domain(onset, cyclic)
        a, dep, work = compile_tree(BASE)
        summary["states"] += work
        reached = routes(BASE, onset, cyclic)
        for j, q in enumerate(qs):
            b, _, work = compile_tree(q)
            summary["states"] += work
            changed = sum((x != y) << i for i, (x, y) in enumerate(zip(BASE, q)))
            dead = not (reached & changed)
            cone = not (dep & changed)
            same = project(a, 1, False) == project(b, 1, False)
            renamed = project(a, 1, True) == project(b, 1, True)
            f = [
                dead,
                cone,
                a == b,
                support(a) == support(b),
                same,
                project(a, 0, True) == project(b, 0, True),
                renamed,
            ]
            counts = [0] * 6
            for flags, weight, bits, ma, mb in joint(a, b):
                for i, k in enumerate(flags):
                    counts[i] += k * weight
                if flags[0] or flags[1] or (flags[4] and not any(flags[:4])):
                    witness.append(
                        dict(
                            q=q,
                            cyclic=cyclic,
                            onset=onset,
                            bits=bits,
                            before=ma,
                            after=mb,
                        )
                    )
            assert not cone or a == b
            assert same == (not any(counts[:4]))
            assert (not renamed) or counts[:2] == counts[2:4]
            assert (a == b) == (not any(counts))
            r = bank[j]
            r["counts"] = [x + y for x, y in zip(r["counts"], counts)]
            events.append(sum(1 << i for i, v in enumerate(counts) if v))
            equal = counts[:2] == counts[2:4]
            inputs.append(
                dict(
                    edit=j,
                    bank=int(cyclic),
                    onset=onset,
                    attrs=list(map(int, f)),
                    single=int(changed.bit_count() == 1),
                )
            )
            if changed.bit_count() == 1:
                inputs[-1]["label"] = int(equal)
            summary.update(["scopes"])
            for name, ok in zip(
                [
                    "dead",
                    "cone",
                    "mask",
                    "support",
                    "point",
                    "unordered_mask",
                    "unordered",
                    "tie",
                    "no_loss",
                    "strictly_hidden",
                ],
                f + [equal, not any(counts[:2]), same and a != b],
            ):
                summary[name] += int(ok)
        summary["dag_nodes"] += size()
    results.append(bank)
(out / "flags.json").write_text(json.dumps(events))
summary["witnesses"] = len(witness)
print(summary, time.process_time() - start, file=sys.stderr)
for name, v in [("features", inputs), ("witness", witness)]:
    with open(out / (name + ".jsonl"), "w") as g:
        for r in v:
            print(json.dumps(r, separators=(",", ":")), file=g)
(out / "bank.json").write_text(json.dumps(dict(summary=summary, banks=results)))
