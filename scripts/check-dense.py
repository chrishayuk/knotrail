#!/usr/bin/env python3
"""Read dense packs without the Rust code, and damaged copies of some small ones.

    python3 scripts/check-dense.py PACK_OR_DIRECTORY [--flips 2000] [--seed 1]

In a directory it takes every dense pack below it. The pin is that in the name.
A pack that is refused is only counted, since some are damaged on purpose. A copy
with a changed byte has to be refused or give exactly the same objects. Half of
the changes in the directory are tried with a pin that fits them.
"""

import argparse
import random
import sys
from collections import Counter
from pathlib import Path

import dense_reader as dense
from ordered2_reader import Refused, digest, parse_pin

SMALL = 40_000
DAMAGED_PACKS = 8


def dense_packs(path):
    """{pin: the different contents that a file of that name has}."""
    found = {}
    for each in sorted(path.rglob("*.pack")) if path.is_dir() else [path]:
        data = each.read_bytes()
        if data.startswith(dense.DENSE_MAGIC):
            found.setdefault(parse_pin(each.suffixes[-2][1:]), set()).add(data)
    return found


def read(data, pin):
    try:
        return dense.check_pack(data, pin)
    except Refused:
        return None


def flip(data, pin, objects, chance):
    """Change one byte and say what came of it."""
    changed = bytearray(data)
    place = chance.randrange(len(data))
    changed[place] ^= chance.randrange(1, 256)
    changed = bytes(changed)
    _, _, end, _, _ = dense.FOOT.unpack_from(data, len(data) - dense.FOOT.size)
    where = "block" if place < end else "directory"
    if place >= end and chance.random() < 0.5:
        pin, where = digest(changed[end:]), "directory with its pin"
    found = read(changed, pin)
    if found is None:
        return f"changes of a {where} refused"
    return f"changes of a {where} without effect" if found == objects else "WRONG OBJECTS"


def main():
    parser = argparse.ArgumentParser(description="Check dense packs completely.")
    parser.add_argument("path", type=Path)
    parser.add_argument("--flips", type=int, default=2000, help="for each damaged pack")
    parser.add_argument("--seed", type=int, default=1)
    arguments = parser.parse_args()
    counts, whole = Counter(), []
    for pin, contents in dense_packs(arguments.path).items():
        for data in contents:
            objects = read(data, pin)
            counts["packs refused" if objects is None else "packs read"] += 1
            counts["objects"] += len(objects or ())
            if objects and len(data) <= SMALL:
                whole.append((data, pin, objects))
    chance = random.Random(arguments.seed)
    for pack in chance.sample(whole, min(DAMAGED_PACKS, len(whole))):
        counts.update(flip(*pack, chance) for _ in range(arguments.flips))
    print(*(f"{count:8} {what}" for what, count in sorted(counts.items())), sep="\n")
    return 0 if counts["packs read"] and not counts["WRONG OBJECTS"] else 1


if __name__ == "__main__":
    sys.exit(main())
