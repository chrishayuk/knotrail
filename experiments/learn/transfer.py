"""BENCH-036. Build receipts from external research inputs, or replay just the derived fixture."""

import argparse
from statistics import median
import gzip
import hashlib
import itertools
import json
from pathlib import Path
import subprocess
import tempfile
import tarfile
import novel


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def qlm(root, archive, tmp):
    source = root / "knotrail-learn-arch-008"
    with tarfile.open(source / "models.tar.gz") as f:
        model = tmp / "model.db"
        model.write_bytes(f.extractfile("models/C-2/model.db").read())
    flags = ["--manifest-path", archive / "qlm/Cargo.toml", "--offline", "--locked"]
    subprocess.run(
        ["cargo", "build", "--release", "--bin", "atlas", *flags], check=True
    )
    meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--no-deps", *flags]
        )
    )
    subprocess.run(
        [Path(meta["target_directory"]) / "release/atlas", model, source / "data", tmp],
        check=True,
    )
    digests = {
        "held": "94d963a763cd145cc76d38141aa3d6f733bfef00105320f170a5164c77b7242f",
        "confirm": "16bad40432ca99c9c209db0b4f515c93ce26fa33ee7c2047a641447d05cde4e5",
    }
    for name, digest in digests.items():
        require(sha(tmp / name) == digest, "QLM score rows changed")
        with (tmp / name).open() as f:
            for i, group in itertools.groupby(map(json.loads, f), key=lambda r: r[0]):
                data = [r[-1] for r in group]
                require(
                    len(data) > 32 and all(len(r) == 36 for r in data),
                    "wrong QLM panel",
                )
                offers = []
                for j in range(8):
                    parent = 1 + 4 * j
                    child = parent + 1
                    gains = [r[0][0] - r[parent][0] for r in data[:4]]
                    decisions = sum(r[0][0] - r[child][0] for r in data[4:32])
                    test = data[32:]
                    offers.append(
                        [
                            gains,
                            decisions,
                            sum(r[0][0] - r[child][0] for r in test),
                            sum(r[child][1] > r[0][1] for r in test),
                            sum(r[child][1] < r[0][1] for r in test),
                        ]
                    )
                yield dict(panel="qlm_" + name, id=str(i), n=len(test), offers=offers)


def zero(root):
    for h in range(12):
        path = root / f"knotrail-zero/search-study/xi/results/lattice-{h}.gz"
        for j, r in enumerate(json.loads(gzip.decompress(path.read_bytes()))):
            require((h, j) == (r["h"], r["j"]), "wrong Zero identity")
            scores = r["pairs"]
            require(scores[0] == "2" * 32, "wrong incumbent")
            base = int(r["wins"][0], 16)
            offers = []
            for i in range(8):
                parent = 1 << i
                child = parent | (1 << ((i + 1) % 8))
                gains = [(int(v) - 2) / 4 for v in scores[parent][:4]]
                changes = [(int(v) - 2) / 4 for v in scores[child]]
                hits = int(r["wins"][child], 16)
                offers.append(
                    [
                        gains,
                        sum(changes[4:16]),
                        sum(changes[16:]),
                        (hits & ~base).bit_count(),
                        (base & ~hits).bit_count(),
                    ]
                )
            yield dict(
                panel="zero_first" if h < 6 else "zero_second",
                id=f"{h}/{j}/{r['parent']}",
                n=16,
                offers=offers,
            )


def build_fixture(root):
    archive = root / "knotrail-learn-arch-009"
    require(
        sha(archive / "SHA256SUMS")
        == "d9a008d4f737fda76e26f76aa58fdcfd89b388df60c79802db6ae637e9afc3d1",
        "archive manifest",
    )
    for line in (archive / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split(maxsplit=1)
        if name.startswith("qlm/") or name == "evidence/sources.json":
            require(sha(archive / name) == digest, name)
    for name, digest in json.loads(
        (archive / "evidence/sources.json").read_text()
    ).items():
        if name.startswith(("knotrail-zero/", "knotrail-learn-arch-008/")):
            require(sha(root / name) == digest, name)
    with tempfile.TemporaryDirectory() as tmp:
        cases = [*zero(root), *qlm(root, archive, Path(tmp))]
    require(len(cases) == 320, "missing cases")
    return cases


def evaluate(exe, cases):
    requests = [
        [[1 + (v > 0) - (v < 0) for v in a[0]] for a in c["offers"]] for c in cases
    ]
    for case in cases:
        values = [row[0] for row in case["offers"]]
        centers = list(map(median, zip(*values, strict=True)))
        requests.append(
            [
                [1 + (v > c) - (v < c) for v, c in zip(row, centers, strict=True)]
                for row in values
            ]
        )
    answers = json.loads(
        subprocess.check_output([exe, "transfer"], input=json.dumps(requests).encode())
    )
    panels = {}
    for case, (context, sham), (relative, _) in zip(
        cases, answers[: len(cases)], answers[len(cases) :], strict=True
    ):
        rows = case["offers"]

        def choose(ids):
            slot = max(sorted(ids), key=lambda i: rows[i][1])
            return slot if rows[slot][1] > 0 else None

        arms = dict(
            context=context,
            sham=sham,
            relative=relative,
            first=[0, 1],
            last=[6, 7],
            gain=sorted(range(8), key=lambda i: -sum(rows[i][0]))[:2],
            all=list(range(8)),
        )
        panel = panels.setdefault(
            case["panel"],
            dict(
                n=0, cases=0, uninformative=0, raw_varies=0, strategies={}, receipts=[]
            ),
        )
        panel["n"] += case["n"]
        panel["cases"] += 1
        panel["uninformative"] += len(set(sum(v > 0 for v in a[0]) for a in rows)) == 1
        panel["raw_varies"] += len(set(tuple(a[0]) for a in rows)) > 1
        panel["receipts"].append(
            [case["id"], context, sham, choose(context), choose(arms["all"])]
        )
        for name in [*arms, "uniform"]:
            pairs = (
                list(itertools.combinations(range(8), 2))
                if name == "uniform"
                else [arms[name]]
            )
            result = panel["strategies"].setdefault(
                name, dict(admitted=0, total=0, gained=0, lost=0)
            )
            for ids in pairs:
                j = choose(ids)
                if j is None:
                    continue
                result["admitted"] += 1 / len(pairs)
                for k, value in zip(
                    ["total", "gained", "lost"], rows[j][2:], strict=True
                ):
                    result[k] += value / len(pairs)
    for panel in panels.values():
        for v in panel["strategies"].values():
            v["mean"] = v["total"] / panel["n"]
    return panels


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("fixture", type=Path)
    args.add_argument(
        "--rebuild",
        type=Path,
        help="source directory containing the historical Zero and Learn archive directories",
    )
    a = args.parse_args()
    if a.rebuild:
        data = json.dumps(build_fixture(a.rebuild), separators=(",", ":")).encode()
        a.fixture.write_bytes(gzip.compress(data, mtime=0))
    raw = gzip.decompress(a.fixture.read_bytes())
    report = evaluate(novel.build(), json.loads(raw))
    print(
        json.dumps(
            dict(fixture=hashlib.sha256(raw).hexdigest(), panels=report),
            separators=(",", ":"),
        )
    )


if __name__ == "__main__":
    main()
