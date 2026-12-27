"""Results are right, and not only the same on both sides of the boundary: each is
compared with plain.py, which shares nothing with the engine."""

import hashlib
import random
import unittest

import knotrail as kt
import plain

NODES = range(1, 8)
TICKS = 7
STEPS = 400
# Each label with how many ticks back, whether it has to be chosen, and whether
# the reader goes on while it waits.
ROLES = {"NOW": (0, False, False), "OLD": (1, False, False), "OLDER": (3, False, False),
         "MAY": (0, True, False), "MAYBE_OLD": (2, True, False), "PART": (0, False, True)}


def digest(*parts):
    """Shows every value, its order and how often it was read."""
    return hashlib.sha256(repr(parts).encode()).digest()[:6]


def choose(node, inputs):
    """Every candidate whose ID and what was read before agree in one bit."""
    bit = digest(node, [(use.id, how, value) for use, how, value in inputs])[0]
    return [use.id for use, _, _ in inputs if ROLES[use.label][1] and (use.id ^ bit) & 1]


def compute(node, label, inputs, observed):
    return digest(node, label, observed, [
        (use.id, use.weight, how, value) for use, how, value in inputs])


def triples(call):
    return [(given.use, given.read, given.value) for given in call.inputs]


def is_waiting(label, observed):
    return label == "Asks" and observed is None


OPERATIONS = kt.Operations(
    kt.pin(b"plain 1"),
    lambda call: compute(call.node.id, call.node.label, triples(call), call.observed),
    select=lambda call: choose(call.node.id, triples(call)),
    waits=lambda call: [kt.OBSERVATION] if is_waiting(call.node.label, call.observed) else [],
    roles={label: kt.Role(delay, candidate, accepts)
           for label, (delay, candidate, accepts) in ROLES.items()})


class Drawn:
    """One random history, kept beside the session as plain lists."""

    def __init__(self, seed):
        self.dice = random.Random(seed)
        self.last = 0
        self.observed, self.replaced = [], {}
        self.labels = {node: self.dice.choice(["Op", "Asks"]) for node in NODES}
        self.rows = {node: self.row(node) for node in NODES}
        self.store = kt.Store()
        commit = self.store.commit(
            [kt.PutNode(node, kt.Declaration(self.labels[node])) for node in NODES]
            + [kt.SetRow(node, self.rows[node]) for node in NODES])
        self.commits = [(commit, dict(self.labels), dict(self.rows))]
        self.session = kt.Session(self.store, commit, OPERATIONS)

    def row(self, node):
        row = []
        for _ in range(self.dice.randrange(4)):
            label = self.dice.choice(list(ROLES))
            # Without a delay only what comes before, so that nothing goes round.
            targets = NODES if ROLES[label][0] else range(1, node)
            if targets:
                self.last += 1
                row.append(kt.Use(self.last, self.dice.choice(targets), label, self.last / 8))
        return row

    def step(self):
        kind = self.dice.choice(["observe", "replace", "restore", "row", "label", "return"])
        node = self.dice.choice(NODES)
        if kind == "observe" and len(self.observed) < TICKS or not self.observed:
            values = {node: b"%d" % self.dice.randrange(9)
                      for node in NODES if self.dice.random() < 0.4}
            self.observed.append(values)
            return self.session.observe(values)
        if kind == "replace":
            at = self.dice.randrange(len(self.observed)), node
            self.replaced[at] = b"%d" % self.dice.randrange(9)
            return self.session.intervene(*at, self.replaced[at])
        if kind == "restore" and self.replaced:
            at = self.dice.choice(sorted(self.replaced))
            del self.replaced[at]
            return self.session.restore(*at)
        if kind == "return":
            commit, self.labels, self.rows = self.dice.choice(self.commits)
            self.labels, self.rows = dict(self.labels), dict(self.rows)
            return self.session.revise(commit)
        if kind == "label":
            self.labels[node] = self.dice.choice(["Op", "Asks"])
            edit = kt.PutNode(node, kt.Declaration(self.labels[node]))
        else:
            self.rows[node] = self.row(node)
            edit = kt.SetRow(node, self.rows[node])
        commit = self.store.commit([edit], [self.session.commit])
        self.commits.append((commit, dict(self.labels), dict(self.rows)))
        return self.session.revise(commit)

    def expected(self):
        def observed(tick, node):
            return self.observed[tick].get(node)

        found = plain.evaluate(
            self.rows, len(self.observed), self.replaced, ROLES,
            lambda tick, node, inputs: choose(node, inputs),
            lambda tick, node, inputs:
                ["observation"] if is_waiting(self.labels[node], observed(tick, node)) else [],
            lambda tick, node, inputs:
                compute(node, self.labels[node], inputs, observed(tick, node)))
        return [[found[tick][node] for node in NODES] for tick in range(len(found))]

    def given(self):
        return [[(result.value, result.waits or []) for result in self.session.results(tick, NODES)]
                for tick in range(self.session.ticks)]


class Plain(unittest.TestCase):
    def test_random_histories_give_what_plain_python_gives(self):
        for seed in range(3):
            drawn, seen = Drawn(seed), {"waits": 0, "kept": 0}
            for number in range(STEPS):
                drawn.step()
                expected = drawn.expected()
                self.assertEqual(drawn.given(), expected, f"seed {seed}, step {number}")
                seen["waits"] += any(missing for tick in expected for _, missing in tick)
                seen["kept"] += len(drawn.observed) == TICKS
            self.assertGreater(min(seen.values()), STEPS // 4, seen)


if __name__ == "__main__":
    unittest.main()
