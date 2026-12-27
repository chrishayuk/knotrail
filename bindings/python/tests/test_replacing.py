"""Replacements on random histories, against an evaluator that knows only Python.

It says for each attempt whether both formulas agree on the cases and on all of the
past, waiting and values put in place included, and the `Graph` has to agree.
"""

import collections
import operator
import os
import random
import struct
import unittest

import knotrail as kt
from knotrail import Graph

SEEDS = range(int(os.environ.get("KNOTRAIL_SEEDS", "60")) * 20)
DO = {"Add": operator.add, "Subtract": operator.sub, "Multiply": operator.mul}


def stands(node, held, old=None, new=None):
    """The bits of what this is with these values in place, or the names it waits
    for. If `old` is met, `new` is computed there."""
    if node in held:
        return struct.pack(">d", held[node])
    if node is old:
        node = new
        old = None
    if node.operation == "Input":
        return frozenset([node.name])
    if node.operation == "Number":
        return struct.pack(">d", node.number)
    sides = [stands(side, held, old, new) for side in node.operands]
    waits = [side for side in sides if isinstance(side, frozenset)]
    if waits:
        return frozenset().union(*waits)
    numbers = [struct.unpack(">d", side)[0] for side in sides]
    if node.operation == "Negate":
        return struct.pack(">d", -numbers[0])
    return struct.pack(">d", DO[node.operation](*numbers))


def below(node, but=()):
    """An operation and all it reads, down to some that are left out."""
    found = [node]
    for side in () if node in but else node.operands:
        if side not in but:
            found += below(side, but)
    return found


class Text:
    """A formula that is not in a graph, to go on with after it has left."""

    def __init__(self, node):
        self.operation, self.name = node.operation, node.name
        self.number, self.node = node.number, node
        self.operands = [Text(side) for side in node.operands]

    def __eq__(self, other):
        return self.node is getattr(other, "node", other)

    def __hash__(self):
        return hash(self.node)


class Random:
    def __init__(self, seed):
        self.random = random.Random(seed)
        self.graph = Graph()
        self.x, self.z = self.graph.input("x"), self.graph.input("z")
        self.given = []

    def number(self):
        return self.random.choice([0, 1, 2, 2, -1])

    def formula(self, least=1):
        nodes = [self.x, self.z]
        for _ in range(self.random.randint(least, 3)):
            left = self.random.choice([nodes[-1], self.random.choice(nodes)])
            right = self.random.choice([*nodes, self.random.choice([0, 1, 2])])
            nodes.append(self.random.choice(list(DO.values()))(left, right))
        return nodes[-1]

    def rewritten(self, node):
        """The same by other operations, which is exact for small integers."""
        if node.operation not in DO:
            return node
        left, right = (self.rewritten(side) for side in node.operands)
        if node.operation == "Subtract":
            return -(right - left) if self.random.random() < 0.3 else left - right
        if node.operation == "Multiply" and right.number == 2:
            return left + left
        return DO[node.operation](*self.random.sample([left, right], 2))

    def run(self, seen):
        pick, graph = self.random, self.graph
        old = self.formula(2)
        reader = old + self.z
        for _ in range(pick.randint(1, 4)):
            case = {one: self.number() for one in (self.x, self.z) if pick.random() < 0.8}
            graph.observe(case)
            self.given.append(case)
        puts = [{} for _ in self.given]
        for _ in range(pick.choice([0, 0, 1, 2])):
            tick = pick.randrange(graph.ticks)
            node = pick.choice([one for one in below(old) if one.operation in DO])
            puts[tick][node] = self.number()
            graph.change(tick, {node: puts[tick][node]})
        before = self.rewritten(old) if pick.random() < 0.6 else self.formula()
        while before.operation not in DO and before.operation != "Negate":
            before = self.formula()
        cases = [{self.x: self.number(), self.z: self.number()}, *(
            {one: self.number() for one in (self.x, self.z) if pick.random() < 0.7}
            for _ in range(pick.randint(0, 2)))]
        was, then = Text(old), Text(before)
        try:
            attempt = graph.try_instead(old, before, cases, needed=1)
        except kt.Misfit:
            seen["misfit"] += 1
            return
        agree = [(stands(was, case), stands(then, case)) for case in cases]
        expected = "same" if all(a == b for a, b in agree) else "different"
        assert attempt.verdict == expected, (attempt, agree)
        for case, (a, b) in zip(attempt.cases, agree):
            is_waiting = isinstance(a, frozenset) and a == b
            assert case.is_same is (None if is_waiting else a == b), (case, a, b)
        assert ("different" in str(attempt)) == (expected == "different"), str(attempt)
        if expected != "same":
            seen["different"] += 1
            return
        self.apply(attempt, old, reader, was, then, puts, seen)

    def apply(self, attempt, old, reader, was, then, puts, seen):
        graph = self.graph
        held = [{**given, **put} for given, put in zip(self.given, puts)]
        differs, on_it, inside = [], [], []
        for tick, values in enumerate(held):
            # What is put in place of the operation itself stands in both.
            own = {node: value for node, value in values.items() if node is not old}
            if old in values:
                on_it.append(tick)
            elif stands(was, own) != stands(then, {**own, **self.given[tick]}):
                differs.append(tick)
            elif stands(was, self.given[tick]) != stands(then, self.given[tick]):
                inside.append(tick)
        hidden = on_it or inside  # The first reason is told, with its first tick.
        text, values = str(old), graph.values(reader)
        try:
            attempt.apply()
        except kt.CannotReplace as no:
            assert differs or hidden, no
            assert no.tick == (differs or hidden)[0], (no, differs, hidden)
            assert ("in place of" in str(no)) == (not differs), (no, differs, hidden)
            seen["differs" if differs else "hidden"] += 1
            assert (str(old), graph.is_edited) == (text, False)
        else:
            assert not differs and not hidden, (attempt, differs, hidden)
            seen["applied"] += 1
            seen["applied, a tick waits"] += None in graph.values(old)
            for tick, value in enumerate(held):
                found = graph.value(old, tick, default=None)
                expected = stands(then, value)
                assert (None if found is None else struct.pack(">d", found)) == (
                    None if isinstance(expected, frozenset) else expected)
        assert list(map(repr, graph.values(reader))) == list(map(repr, values))


class Replacing(unittest.TestCase):
    def test_random_replacements_are_judged_as_an_evaluator_does(self):
        seen = collections.Counter()
        for seed in SEEDS:
            with self.subTest(seed=seed):
                Random(seed).run(seen)
        for what in ("misfit", "different", "differs", "hidden", "applied",
                     "applied, a tick waits"):
            self.assertGreater(seen[what], 0, seen)
        print(f"{len(SEEDS)} replacements, {dict(seen)}")


if __name__ == "__main__":
    unittest.main()
