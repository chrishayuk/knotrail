"""Declarations, edits and stores."""

import os
from dataclasses import dataclass, field
from typing import NamedTuple

from ._library import Handle, bits, call, from_bits, pin

# Ancestors that a merge or a check may look at, unless told otherwise.
COMMITS = 1 << 20


class Uint(int):
    """A property that is unsigned. A plain int is signed."""


class Resource(NamedTuple):
    """A payload held elsewhere, by its digest and length."""

    pin: bytes
    length: int


def typed(name, value):
    if isinstance(value, bool):
        return [name, "bool", value]
    if isinstance(value, Uint):
        return [name, "uint", int(value)]
    if isinstance(value, int):
        return [name, "int", value]
    if isinstance(value, float):
        return [name, "float", bits(value)]
    if isinstance(value, str):
        return [name, "text", value]
    if isinstance(value, bytes):
        return [name, "bytes", value.hex()]
    if isinstance(value, Resource):
        return [name, "resource", [value.pin.hex(), value.length]]
    raise TypeError(f"{name} cannot be a {type(value).__name__}")


READ = {
    "uint": Uint, "float": from_bits, "bytes": bytes.fromhex,
    "resource": lambda value: Resource(bytes.fromhex(value[0]), value[1])}


def properties(raw):
    return {name: READ.get(kind, lambda same: same)(value) for name, kind, value in raw}


@dataclass(frozen=True)
class Declaration:
    label: str
    properties: dict = field(default_factory=dict)
    origin: int = 1

    def raw(self):
        return {"label": self.label, "origin": self.origin,
                "properties": [typed(*pair) for pair in self.properties.items()]}


@dataclass(frozen=True)
class Occurrence(Declaration):
    """A declaration in a graph."""

    id: int = 0


@dataclass(frozen=True)
class Use:
    """One ordered use. Its slot is its place in the row."""

    id: int
    target: int
    label: str = "USES"
    weight: float = 1.0
    port: int = 0
    properties: dict = field(default_factory=dict)
    origin: int = 1

    def raw(self):
        role = Declaration(self.label, self.properties, self.origin).raw()
        return {"id": self.id, "target": self.target, "port": self.port,
                "weight": bits(self.weight), **role}


def occurrence(raw):
    return Occurrence(raw["label"], properties(raw["properties"]), raw["origin"], raw["id"])


def a_use(raw):
    return Use(raw["id"], raw["target"], raw["label"], from_bits(raw["weight"]), raw["port"],
               properties(raw["properties"]), raw["origin"])


class PutNode(NamedTuple):
    id: int
    declaration: Declaration

    def raw(self):
        return {"edit": "put_node", "id": self.id, **self.declaration.raw()}


class RemoveNode(NamedTuple):
    id: int

    def raw(self):
        return {"edit": "remove_node", "id": self.id}


class InsertUse(NamedTuple):
    """Put a use before the one in this slot."""

    owner: int
    slot: int
    use: Use

    def raw(self):
        return {"edit": "insert_use", "owner": self.owner, "slot": self.slot,
                "use": self.use.raw()}


class ReplaceUse(NamedTuple):
    use: Use

    def raw(self):
        return {"edit": "replace_use", "use": self.use.raw()}


class RemoveUse(NamedTuple):
    id: int

    def raw(self):
        return {"edit": "remove_use", "id": self.id}


class SetRow(NamedTuple):
    owner: int
    uses: list

    def raw(self):
        return {"edit": "set_row", "owner": self.owner, "uses": [use.raw() for use in self.uses]}


class Graph(NamedTuple):
    """What a commit says about its graph."""

    state: bytes
    parents: list
    nodes: int
    uses: int


class Store(Handle):
    """Commits in memory, and in a repository on disk if there is a path."""

    def __init__(self, path=None):
        """An empty store in memory, or the repository at this path."""
        super().__init__(call("open", path=None if path is None else os.fspath(path)))

    @classmethod
    def create(cls, path):
        """Make a new repository. Its directory must exist."""
        store = cls.__new__(cls)
        Handle.__init__(store, call("create", path=os.fspath(path)))
        return store

    def _call(self, do, **fields):
        return call(do, store=self.number, **fields)

    def commit(self, edits, parents=(), branch=None):
        """Commit edits to the first parent, and publish that on a branch if one
        is named. Without a branch it stays in memory."""
        return bytes.fromhex(self._call(
            "commit", edits=[edit.raw() for edit in edits],
            parents=[parent.hex() for parent in parents], branch=branch))

    def merge(self, ours, theirs, branch=None, commits=COMMITS):
        return bytes.fromhex(self._call(
            "merge", ours=ours.hex(), theirs=theirs.hex(), branch=branch, commits=commits))

    def import_snapshot(self, snapshot, expected=None, branch=None):
        """Commit an ordered1 snapshot. Give the digest you expect, if you know it."""
        return bytes.fromhex(self._call(
            "import", snapshot=snapshot.hex(), pin=(expected or pin(snapshot)).hex(),
            branch=branch))

    def attach(self, segment, expected):
        """Add the commits of a segment, if it has this digest."""
        self._call("attach", segment=segment.hex(), pin=expected.hex())

    def heads(self):
        """The newest commit of each branch."""
        return {name: bytes.fromhex(tip) for name, tip in self._call("heads")}

    def start_branch(self, name, origin):
        """Start a branch at the tip of another one, or at any published commit."""
        where = {"from": origin} if isinstance(origin, str) else {"commit": origin.hex()}
        return bytes.fromhex(self._call("branch", name=name, **where))

    def verify(self, commit, commits=COMMITS):
        """Check a commit and everything before it. Returns the number of commits."""
        return self._call("verify", commit=commit.hex(), commits=commits)

    def graph(self, commit):
        raw = self._call("describe", commit=commit.hex())
        return Graph(bytes.fromhex(raw["state"]),
                     [bytes.fromhex(parent) for parent in raw["parents"]],
                     raw["nodes"], raw["uses"])

    def nodes(self, commit):
        """Occurrences by ascending ID."""
        return [occurrence(raw) for raw in self._call("nodes", commit=commit.hex())]

    def row(self, commit, node):
        """All uses of an occurrence in slot order."""
        return [a_use(raw) for raw in self._call("row", commit=commit.hex(), node=node)]
