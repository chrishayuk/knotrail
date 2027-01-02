"""Post hoc. Could scramble's raw uncertified clauses have worked anyway?"""

from replication import W, seeds, e, ev, random, json

perm = list(range(42))
random.Random(3016).shuffle(perm)
out = []
for s in seeds:
    d = W / str(s)
    z = json.loads((d / "scramble_graph.json").read_text())
    clauses = [set(map(tuple, r["tests"])) for r in z["rules"]]
    counts = [[0, 0] for _ in clauses]
    for path, profit in map(e.unpack, (d / "held.txt").read_text().splitlines()):
        b = e.board(path)
        for k, y in enumerate(profit):
            if y == -2:
                continue
            win = ev.verify.win(e.sample(path, k)["facts"], k, len(b[k]))
            facts = e.sample(path, k, perm)["facts"]
            args = [k] + [sum(row[i] == k for row in facts) for i in range(3)]

            def image(v, op):
                a = args[op["arg"]]
                return dict(Read=v, Add=v + a, Subtract=v - a, Multiply=v * a)[op["op"]]

            rendered = {
                (image(x, z["plan"][0]), image(j, z["plan"][1]), v) for x, j, v in facts
            }
            for c, m in zip(clauses, counts):
                if c <= rendered:
                    m[int(win)] += 1
    out.append(dict(seed=s, nonwinning_winning=counts))
print(json.dumps(out, indent=2))
