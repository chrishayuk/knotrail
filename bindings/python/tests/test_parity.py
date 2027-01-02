"""`Graph` against a Rust program that does the same straight on the engine.

They share the engine and nothing else, so this shows that the layer and the
boundary lose and add nothing. It cannot show a fault of the engine.
"""

import collections
import math
import os
import random
import subprocess
import sys
import tempfile
import unittest

import arithmetic
import knotrail as kt
from arithmetic import shown

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.environ["KNOTRAIL_ARITHMETIC"]
SPECIAL = [math.inf, -math.inf, math.nan, -0.0, 5e-324, 1e308, 0.1, 1 / 3]
SEEDS = range(int(os.environ.get("KNOTRAIL_SEEDS", "60")))
STEPS = 60


def output(*command):
    ran = subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True)
    return ran.stdout


def rust(*words):
    return output(RUST, *words)


def python(*words):
    return output(sys.executable, os.path.join(HERE, "arithmetic.py"), *words)


class Random:
    """Makes up steps while it carries them out, since most depend on the graph."""

    def __init__(self, seed):
        self.random = random.Random(seed)
        self.script = arithmetic.Script()
        self.lines, self.said = [], []
        self.instead_said = collections.Counter()
        self.graph = self.script.graph

    def do(self, *words):
        line = " ".join(str(word) for word in words)
        [said] = self.script.run([line])
        self.lines.append(line)
        self.said.append(said)
        return ": refused " not in said

    def number(self):
        if self.random.random() < 0.1:
            return self.random.choice(SPECIAL)
        return float(self.random.randint(-3, 3))

    def finite(self):
        return shown(float(self.random.randint(-3, 3)))

    def node(self, *labels):
        nodes = [node.id for node in self.graph.nodes if not labels or node.operation in labels]
        return self.random.choice(nodes)

    def given(self, *labels, least=0):
        nodes = [node.id for node in self.graph.nodes if not labels or node.operation in labels]
        some = self.random.sample(nodes, self.random.randint(least, min(3, len(nodes))))
        return [f"{node}={shown(self.number())}" for node in some]

    def tick(self):
        return self.random.randrange(self.graph.ticks)

    def edit(self):
        kind = self.random.choice(["add", "add", "swap", "operands", "set", "remove"])
        if kind == "add":
            self.do("operation", self.random.choice(list(arithmetic.BUILD)), self.node(),
                    self.node())
        elif kind == "swap":
            self.do("swap", self.node(*arithmetic.BUILD))
        elif kind == "operands":
            self.do("operands", self.node(*arithmetic.BUILD), self.node(), self.node())
        elif kind == "set":
            self.do("set", self.node("Number", "Parameter"), self.finite())
        else:
            read = {one.id for node in self.graph.nodes for one in node.operands}
            free = [node.id for node in self.graph.nodes
                    if node.id not in read and node.operation in arithmetic.BUILD]
            if len(free) > 1:
                self.do("remove", self.random.choice(free))

    def run(self):
        """Returns whether everything is known at the end."""
        for name in "xyz":
            self.do("input", name)
        self.do("parameter", "a", self.finite())
        self.do("parameter", "b", self.finite())
        self.do("number", self.finite())
        for label in arithmetic.BUILD:
            self.do("operation", label, self.node(), self.node())
        self.do("negate", self.node())
        self.do("commit")
        for _ in range(3):
            self.do("observe", *self.given("Input", "Parameter"))
        if not self.graph.ticks:
            return False  # Something divides by a zero in the graph, whatever is given.
        for _ in range(STEPS):
            kind = self.random.choices(
                ["edit", "observe", "change", "restore", "probe", "limit", "lazy", "dump",
                 "instead"],
                [4, 3, 6, 2, 3, 1, 1, 1, 1])[0]
            if kind == "edit":
                for _ in range(self.random.randint(1, 3)):
                    self.edit()
                if not self.do("commit"):
                    self.do("discard")
            elif kind == "observe":
                self.do("observe", *self.given("Input", "Parameter"))
            elif kind == "change":
                self.do("change", self.tick(), *self.given(least=1))
            elif kind == "restore":
                node = self.node()
                other = [f"{one}=-" for one in {node, self.node()}]
                self.do("change", self.tick(), *other)
            elif kind == "probe":
                tick = self.random.choice([self.tick(), self.graph.ticks])
                self.do("probe", tick, self.node(), *self.given())
            elif kind == "instead":
                self.instead()
            elif kind == "limit":
                self.do("limit", self.random.choice(["-", 3, 8, 20]))
            elif kind == "lazy" and not self.lazy():
                return False
            elif kind == "dump":
                self.do("dump")
        self.do("dump")
        return True

    def instead(self):
        """Something that computes the same in another way, or happens to on one case."""
        self.do("limit", "-")
        node = self.graph._expression(int(self.node(*arithmetic.BUILD)))
        left, right = node.operands
        if self.random.random() < 0.7 and node.operation in ("Add", "Multiply"):
            self.do("operation", node.operation, right.id, left.id)
        else:
            self.do("operation", self.random.choice(list(arithmetic.BUILD)), left.id, right.id)
        new = self.graph.nodes[-1].id
        if not self.do("commit"):
            self.do("discard")
            return
        if self.random.random() < 0.3:
            # The formula, not what is put in its place, has to agree.
            self.do("change", self.tick(), f"{node.id}={shown(self.number())}")
        case = [f"{one.id}={shown(self.number())}" for one in self.graph.nodes
                if one.operation == "Input"]
        fork = self.graph.fork()
        given = {fork._expression(int(id)): arithmetic.number(bits)
                 for id, bits in (one.split("=") for one in case)}
        try:
            outcome = self.script.instead(fork, node.id, new, given)
        except (kt.Misfit, kt.OperationRefused, kt.Cycle):
            return
        except ValueError:
            # An operation that reads itself, while a value at each tick hides that.
            return self.assert_cycle(node)
        if outcome is not None:
            self.do("instead", node.id, new, *case)
            [said] = self.said[-1:]
            self.instead_said[said.split(": ")[1].split()[0]] += 1

    def assert_cycle(self, node):
        todo, seen = list(node.operands), set()
        while todo:
            one = todo.pop()
            if one.id not in seen:
                seen.add(one.id)
                todo += one.operands
        assert node.id in seen, node

    def lazy(self):
        self.do("limit", "-")
        self.do("demand")
        for _ in range(5):
            self.do("change", self.tick(), *self.given(least=1))
            self.do("read", self.tick(), self.node())
        return self.do("settle")


class Parity(unittest.TestCase):
    maxDiff = 2000

    def test_random_histories_are_the_same_with_and_without_the_layer(self):
        refused, steps, known = collections.Counter(), 0, 0
        instead = collections.Counter()
        with tempfile.TemporaryDirectory() as directory:
            for seed in SEEDS:
                with self.subTest(seed=seed):
                    made = Random(seed)
                    known += made.run()
                    instead.update(made.instead_said)
                    file = os.path.join(directory, str(seed))
                    with open(file, "w", encoding="utf-8") as script:
                        script.write("\n".join(made.lines))
                    said = rust("script", file).splitlines()
                    mine = "\n".join(made.said).splitlines()
                    for one, other in zip(mine, said):
                        self.assertEqual(one, other)
                    self.assertEqual(len(mine), len(said))
                    steps += len(made.lines)
                    refused.update(line.split(": refused ")[1].split()[0] for line in mine
                                   if ": refused " in line)
        # Otherwise the steps have missed what they are for.
        for kind in ("operation", "cycle", "budget", "stranded"):
            self.assertGreater(refused[kind], 0, refused)
        self.assertGreater(min(instead["replaced"], instead["cannot"]), 0, instead)
        self.assertGreater(known, len(SEEDS) // 2)
        print(f"{len(SEEDS)} histories, {steps} steps, refused {dict(refused)}, "
              f"replacing {dict(instead)}")

    def test_learning_and_correcting_give_the_same_bits_and_counts(self):
        with tempfile.TemporaryDirectory() as mine, tempfile.TemporaryDirectory() as its:
            said = python("learn", mine)
            self.assertEqual(said, rust("learn", its))
            values = [line.split("every value ")[1] for line in said.splitlines()
                      if "every value" in line]
            main, corrected, clean = values
            self.assertEqual(corrected, clean)
            self.assertNotEqual(main, clean)
            # Each goes on, in a new process, with what the other one has saved.
            more = python("carry-on", its, "corrected", "more", "100")
            self.assertEqual(more, rust("carry-on", mine, "corrected", "more", "100"))
            # Opening ran nothing.
            self.assertEqual(more.splitlines()[0], "0")
            self.assertIn("more: 2100 ticks", more)
            self.assertEqual(python("carry-on", mine, "more", "most", "9"),
                             rust("carry-on", its, "more", "most", "9"))


class Examples(unittest.TestCase):
    """The numbers of the Rust demonstrations that this began with."""

    def run_example(self, name, *words):
        return output(sys.executable, os.path.join(arithmetic.EXAMPLES, name), *words)

    def test_the_first_program(self):
        counts = [(37, 5, 5), (67, 3, 2), (67, 1, 1)]
        self.assertEqual(self.run_example("hello.py"), "".join(
            f"{value}.0 <Work: examined {examined}, ran {ran}, reused 0>\n"
            for value, examined, ran in counts))

    def test_learning(self):
        said = self.run_example("learning.py")
        for expected in ("a 4.114500   b 1.815813", "after 730 experiences",
                         "  37.000000\n", " 3007.000052\n", "  -53.000001\n"):
            self.assertIn(expected, said)

    def test_histories(self):
        with tempfile.TemporaryDirectory() as path:
            said = self.run_example("histories.py", path)
            for expected in ("gives 193.339762", "gives 1109.048452", "replaced: 3987", ": True",
                             "until experience 679", "saved: corrected, main"):
                self.assertIn(expected, said)
            said = self.run_example("histories.py", path, "corrected", "continued")
            self.assertIn("continued has 2100", said)


if __name__ == "__main__":
    unittest.main()
