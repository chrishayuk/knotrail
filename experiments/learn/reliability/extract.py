"""Read exposed synthetic receipts once and retain only the stalled cases."""

from pathlib import Path
import hashlib, json, gzip, sys

root = Path(sys.argv[1])
files = {}


def load(name):
    f = root / "evidence" / name
    h = hashlib.sha256(f.read_bytes()).hexdigest()
    assert h + "  evidence/" + name in (root / "SHA256SUMS").read_text().splitlines()
    files[name] = h
    with gzip.open(f, "rt") as g:
        return list(map(json.loads, g)) if "jsonl" in name else json.load(g)


obs = load("observed.jsonl.gz")
score = load("scoring.jsonl.gz")
plans = [load(f"choices-{t}.json.gz") for t in range(12)]
out = []
for i in range(120):
    for j in range(8):
        late = []
        record = []
        for t in range(12):
            q = obs[i + 120 * t]
            s = score[i + 120 * t]
            assert q["group"] == s["group"]
            row = q["receipts"][9][j]
            vote = plans[t]["temporal"]
            assert (
                vote["pin"]
                == "ff9d81a23c1daeb1990c069ec4cd156f2aa82e7f37eda356386b740b162ca214"
            )
            if row["action"] == "X":
                assert (
                    row["chosen"] is None
                    and row["late"] is None
                    and row["early"] is None
                    and all(x is None for x in row["paid"])
                )
                assert len(late) == 1 and late[0] <= 2
                key, attrs, offers = vote["views"][8 * i + j]
                assert (attrs[2], attrs[5]) == (1, -1)
                a = row["active"]
                if not record:
                    arm = a
                assert arm == a
                l = None if a is None else s["late"][j * 8 + a]
                e = None if a is None else s["early"][j * 8 + a]
                record.append(
                    [key, t, attrs[2], attrs[5], vote["reasons"][8 * i + j], e, l]
                )
            else:
                assert not record
                if row["late"] is not None:
                    late.append(row["late"])
        if record:
            out.append(
                dict(
                    group=q["group"],
                    arm=arm,
                    world=s["law"],
                    row=j,
                    prior=late[0],
                    records=record,
                )
            )
assert sum(len(x["records"]) for x in out) == 2993 and len(out) == 273
print(
    json.dumps(
        dict(source="f8bd484d", files=files, pin=vote["pin"], stalled=out),
        sort_keys=True,
        separators=(",", ":"),
    )
)
