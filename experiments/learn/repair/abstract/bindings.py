"""Synthetic consumer. Generate observations and score. All induction and inference use frozen Rust."""

from pathlib import Path
import itertools, json, os, random, subprocess

D = Path(os.environ["WORK"])
B = Path(os.environ["WORKER"])
I = Path(os.environ["INVENT"])


def ask(cmd, **req):
    x = json.loads(subprocess.check_output(cmd, input=json.dumps(req).encode()))
    assert x["ok"], x
    return x


def invent(**req):
    return ask([I, D / "library"], **req)


pairs = list(itertools.product(range(4), repeat=2))
pin = None
out = {}
for idx, fn in enumerate([lambda a, b: int(a == b), lambda a, b: a - b], 1):
    res = invent(
        op="search",
        pin=pin,
        lessons=[[a, b, fn(a, b)] for a, b in pairs],
        pool=pairs,
        depth=1,
        loops=False,
        guard=False,
        small=True,
        commit=True,
    )
    pin = invent(op="promote", pin=res["pin"], id=idx, enabled=True)["pin"]
    out[str(idx)] = dict(definition=res["search"]["definition"], pin=pin)


def model(name, lessons, ids=[1], depth=2, calls=3):
    cmd = [B, D / "library", D / name]
    m = ask(
        cmd,
        op="fit",
        lessons=lessons,
        ids=ids,
        source=pin,
        calls=calls,
        depth=depth,
        limit=2000000,
    )
    assert m == ask(cmd, op="read", pin=m["pin"])
    out[name] = dict(fit=m)

    def run(key, x, y=None, **options):
        z = ask(cmd, op="audit", rows=x, pin=m["pin"], **options)
        answers = z["answers"]
        out[name][key] = {k: z[k] for k in ["work", "cached", "recheck"]}
        out[name][key].update(
            groups=len(z["groups"]), rows=len(x), refused=answers.count(None)
        )
        if y is not None:
            out[name][key].update(
                correct=sum(a == b for a, b in zip(answers, y, strict=True)),
                wrong=sum(a != None and a != b for a, b in zip(answers, y)),
            )
        return z

    return run


# Each story gives eight values, in an unordered bag with varying names.
# The supplied header indexes possible keys. Expose physical and indexed values together.
def views(rng, v, low):
    keys = rng.sample(range(low + 5000, low + 9000), 8)
    facts = list(zip(keys, v))
    rng.shuffle(facts)
    return [b for _, b in facts] + [dict(facts)[key] for key in keys]


def story(seed, low, n):
    rng = random.Random(seed)
    rows = []
    for i in range(n):
        giver, recipient, a, b, location, extra = rng.sample(range(low, low + 4000), 6)
        actor = [giver, recipient][i % 2]
        moved = [a, b][(i // 2) % 2]
        opened = moved if actor == recipient else (b if moved == a else a)
        v = [recipient, b, a, opened, actor, extra, giver, location]
        rows.append((views(rng, v, low), int(a == moved)))
    return rows


train = story(403, 10, 64)
test = story(600, 20000, 512)
x = [a for a, b in test]
y = [b for a, b in test]
raw = model("physical", [(a[:8], b) for a, b in train])
raw("fresh", [a[:8] for a in x], y)
shallow = model("shallow", train, calls=2)
shallow("fresh", x, y)
joint = model("joint", train)
pred = joint("fresh", x, y)
assert pred["answers"] == [int((r[8] == r[12]) == (r[10] == r[11])) for r in x] == y
joint("inverted_possession", x, [1 - b for b in y])
relocated = [r[7::-1] + r[8:] for r in x]
joint("moved", relocated, y)


def swap(r, a, b):
    s = r.copy()
    s[a], s[b] = s[b], s[a]
    return s


joint("change_role_key", [swap(r, 8, 14) for r in x], y)
joint("swap_people", [swap(r, 8, 14) for r in x], [1 - b for b in y])
joint("swap_candidates", [swap(r, 9, 10) for r in x], [1 - b for b in y])
assert all(a is None for a in joint("withdraw", x, y, cut=1)["answers"])
assert joint("restore", x, y) == pred
narrow = model("one_opener", train[1::2])
narrow("fresh", x, y)
# A second independent use. Choose the operands and the operation, preserving order.
rng = random.Random(825)


def diff(n, low):
    vs = [views(rng, rng.sample(range(low, low + 2000), 8), low) for _ in range(n)]
    return [(r, r[14] - r[9]) for r in vs]


delta = model("ordered", diff(48, 20), ids=[1, 2], depth=1, calls=1)
rows, labels = zip(*diff(512, 16000))
delta("fresh", rows, labels)
delta("exchange", [swap(row, 14, 9) for row in rows], labels)


# Controlled event. Lucy 31, Tom 32, red ball 41, book 42, garden 51.
# First branch choice determines the transferred object and both location consequences.
def event(person, thing):
    return views(random.Random(72), [32, 42, 41, thing, person, 73, 31, 51], 100)


cases = [event(p, t) for p in [31, 32] for t in [41, 42]]
m = joint("completions", cases)
assert len(m["groups"]) == 1
assert m["answers"] == [0, 1, 1, 0]


def consensus(indices):
    v = {m["answers"][i] for i in indices}
    return v.pop() if len(v) == 1 else None


out["Lucy"] = dict(
    completions=m["answers"],
    before=consensus(range(4)),
    person_only=consensus([0, 1]),
    item_only=consensus([1, 3]),
    both=consensus([1]),
    withdraw_person=consensus([1, 3]),
    restore=consensus([1]),
    competing=[dict(moved=k, garden=k, retained=83 - k) for k in [41, 42]],
)
if __name__ == "__main__":
    print(json.dumps(out, indent=2, sort_keys=True))
