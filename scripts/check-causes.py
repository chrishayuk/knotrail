#!/usr/bin/env python3
"""Compute the causes of the fixtures without the Rust code and compare them.

This follows docs/causes.md and what that page takes from docs/ordered2-format.md.
It needs nothing but the standard library. tests/causes.rs compares the same files
with what the Rust code gives.
"""

import hashlib
import json
import os
import sys

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../tests/data")
# With numerical rules that are declared, and without.
FIXTURES = ("causes.json", "causes-undeclared.json")

(OPERATION, USE, CAUSED, IDENTIFIED, BEFORE_START, OBSERVED, REPLACED, BLOCKED, PENDING, WATCHED,
 FOUND) = range(11)
METHOD, VERSION, NUMERICS = 12, 13, 14
TAGS = {*range(11), METHOD, VERSION, NUMERICS}
LEAD = b"knotrail.cause.2"
BOOL, INT, UINT, FLOAT, TEXT, BYTES, RESOURCE = range(7)


def u64(number):
    return number.to_bytes(8, "little")


def bits(text):
    """Eight bytes of a float, which the fixture gives as one hexadecimal number."""
    return u64(int(text, 16))


def name(text):
    raw = text.encode("ascii")
    return bytes([len(raw)]) + raw


def blob(raw):
    return u64(len(raw)) + raw


def resource(text):
    pin, length = text.split()
    return bytes.fromhex(pin) + u64(int(length))


PROPERTIES = {
    "bool": (BOOL, lambda text: bytes([text == "true"])),
    "int": (INT, lambda text: int(text).to_bytes(8, "little", signed=True)),
    "uint": (UINT, lambda text: u64(int(text))),
    "float": (FLOAT, bits),
    "text": (TEXT, lambda text: blob(bytes.fromhex(text))),
    "bytes": (BYTES, lambda text: blob(bytes.fromhex(text))),
    "resource": (RESOURCE, resource),
}


def declaration(given):
    raw = u64(given["origin"]) + name(given["label"])
    for text, kind, value in sorted(given["properties"], key=lambda p: p[0].encode()):
        tag, encode = PROPERTIES[kind]
        raw += name(text) + bytes([tag]) + encode(value)
    return raw


def stored_use(use):
    return (u64(use["id"]) + u64(use["target"]) + bits(use["weight"])
            + use["port"].to_bytes(4, "little") + declaration(use))


def topic(pair):
    kind, key = pair
    return hashlib.sha256(blob(kind.encode()) + bytes.fromhex(key)).digest()


class Digest:
    """The fields of one cause."""

    met = set()

    def __init__(self):
        self.sha = hashlib.sha256()

    def field(self, tag, raw=b""):
        self.met.add(tag)
        self.sha.update(bytes([tag]) + blob(raw))


class Causes:
    def __init__(self, given):
        self.version = bytes.fromhex(given["version"])
        self.numerics = given["numerics"]
        self.ticks = [{node["id"]: node for node in tick} for tick in given["ticks"]]
        self.known = {}

    def read(self, tick, use, is_asked, is_provenance):
        """The field for what one use reads."""
        at = tick - use["delay"]
        if use["candidate"] and not (is_asked and use["selected"]):
            return BLOCKED, b""
        if at < 0 or use["target"] not in self.ticks[at]:
            return BEFORE_START, b""
        if use["value_only"] and not is_provenance:
            identity = self.ticks[at][use["target"]]["identity"]
            return (IDENTIFIED, bytes.fromhex(identity)) if identity else (PENDING, b"")
        return CAUSED, self.digest(at, use["target"], True)

    def is_waiting(self, tick, use):
        """Whether a use that is always read keeps its reader waiting."""
        at = tick - use["delay"]
        target = self.ticks[at].get(use["target"]) if at >= 0 else None
        return (not use["candidate"] and not use["goes_on_without"]
                and target is not None and target["identity"] is None)

    def digest(self, tick, number, is_provenance):
        key = tick, number, is_provenance
        if key not in self.known:
            self.known[key] = self.compute(*key)
        return self.known[key]

    def compute(self, tick, number, is_provenance):
        node, out = self.ticks[tick][number], Digest()
        out.field(VERSION, LEAD)
        out.field(OPERATION, self.version)
        if self.numerics:
            out.field(NUMERICS, bytes.fromhex(self.numerics))
        out.field(OPERATION, u64(number))
        out.field(OPERATION, declaration(node))
        if node["method"]:
            out.field(METHOD, bytes.fromhex(node["method"]))
        if node["replaced"]:
            out.field(REPLACED, bytes.fromhex(node["replaced"]))
            return out.sha.digest()
        is_asked = not any(self.is_waiting(tick, use) for use in node["uses"])
        for use in node["uses"]:
            out.field(USE, stored_use(use))
            out.field(*self.read(tick, use, is_asked, is_provenance))
        if node["observed"]:
            out.field(OBSERVED, bytes.fromhex(node["observed"]))
        for watched in sorted(topic(pair) for pair in node["watches"]):
            out.field(WATCHED, watched)
            for other, found in sorted(self.ticks[tick].items()):
                if watched in map(topic, found["topics"]):
                    out.field(FOUND, u64(other))
                    out.field(FOUND, declaration(found))
        return out.sha.digest()


def main():
    differ, count, declared = [], 0, set()
    for fixture in FIXTURES:
        with open(os.path.join(DATA, fixture), encoding="utf-8") as file:
            causes = Causes(json.load(file))
        declared.add(causes.numerics is not None)
        for tick, nodes in enumerate(causes.ticks):
            for number, node in nodes.items():
                for what, is_provenance in (("cause", False), ("provenance", True)):
                    count += 1
                    if causes.digest(tick, number, is_provenance).hex() != node[what]:
                        differ.append(f"{fixture}: {what} of {number} at tick {tick} differs")
    if len(declared) != 2:
        differ.append("numerical rules are not both declared and left out")
    # A fixture that leaves out a rule would show nothing about it.
    differ += [f"no cause has a field {tag}" for tag in sorted(TAGS - Digest.met)]
    print("\n".join(differ) or f"{count} causes and provenances as in the fixtures")
    return 1 if differ or not count else 0


if __name__ == "__main__":
    sys.exit(main())
