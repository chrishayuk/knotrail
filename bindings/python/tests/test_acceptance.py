"""Run, intervene, recompute, compare with a cold run in a fresh process, go on
and return, with every line equal to that of a Rust program. Values and waiting
are also compared with plain.py, which shares nothing with the engine."""

import os
import subprocess
import sys
import tempfile
import unittest

import plain
from sequence import FIRST_GRAPH, STEPS

HERE = os.path.dirname(os.path.abspath(__file__))
PYTHON = [sys.executable, os.path.join(HERE, "sequence.py")]
# The program built from bindings/c/examples/sequence.rs.
RUST = [os.environ["KNOTRAIL_SEQUENCE"]]


def output(program, *arguments):
    ran = subprocess.run([*program, *arguments], stdout=subprocess.PIPE, check=True, text=True)
    return ran.stdout


def by_step(text):
    """What each step printed, without the traces: a cold run runs more."""
    steps = {}
    for line in text.splitlines():
        if line.startswith("step "):
            steps[int(line.split()[1])] = current = []
        elif not line.startswith("trace ") and steps:
            current.append(line)
    return steps


class Acceptance(unittest.TestCase):
    maxDiff = 2000

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.python = os.path.join(temporary.name, "python")
        self.rust = os.path.join(temporary.name, "rust")
        os.mkdir(self.python)
        os.mkdir(self.rust)

    def test_python_and_rust_print_the_same_and_so_does_a_cold_run(self):
        warm = output(PYTHON, "warm", self.python)
        self.assertEqual(warm, output(RUST, "warm", self.rust))
        # Each goes on from what the other one saved, on its own copy.
        os.rename(os.path.join(self.python, "saved"), os.path.join(self.python, "swap"))
        os.rename(os.path.join(self.rust, "saved"), os.path.join(self.python, "saved"))
        os.rename(os.path.join(self.python, "swap"), os.path.join(self.rust, "saved"))
        resumed = output(PYTHON, "resume", self.python)
        self.assertEqual(resumed, output(RUST, "resume", self.rust))

        before = resumed[:resumed.index("step ")]
        self.assertIn(" recalled", before)
        self.assertNotIn(" ran", before)
        steps = {**by_step(warm), **by_step(resumed)}
        self.assertEqual(sorted(steps), list(range(15)))
        restarted = [line for line in before.splitlines() if not line.startswith("trace ")]
        self.assertEqual(restarted, steps[7])
        self.covers(steps, warm + resumed)
        supply = plain.Supply(FIRST_GRAPH)
        for number, step in enumerate(STEPS):
            supply.take(step)
            given = [line.rsplit(" ", 2)[0] for line in steps[number] if line[0].isdigit()]
            self.assertEqual(given, supply.lines(), f"step {number}")
        for last, lines in steps.items():
            commit = next(line.split()[1] for line in lines if line.startswith("commit "))
            cold = output(PYTHON, "cold", self.python, str(last), commit)
            self.assertEqual(cold, output(RUST, "cold", self.rust, str(last), commit))
            for step, found in by_step(cold).items():
                expected = steps[step]
                if step == last:  # The refusal itself is not repeated.
                    expected = [line for line in expected
                                if not line.startswith(("refused", "stopped"))]
                self.assertEqual(found, expected, f"cold from {last}, step {step}")

    def covers(self, steps, text):
        """The cases that the sequence was written for do occur."""
        def value(step, tick, node):
            start = f"{tick} {node} "
            return next(line for line in steps[step] if line.startswith(start)).split()[2]

        self.assertIn("refused 1 at 2: ValueError", steps[5])
        self.assertIn("stopped", steps[8])
        self.assertEqual(steps[5][1:], steps[4])
        self.assertEqual(steps[8][1:], steps[7])
        self.assertEqual(value(0, 0, 8), "observation")
        # An edit that the cap hides shows once less flows.
        self.assertEqual(value(3, 1, 5), value(2, 1, 5))
        self.assertNotEqual(value(3, 1, 4), value(2, 1, 4))
        # An observation makes the reserve eligible, so the district gets more
        # than the cap lets through.
        self.assertEqual(value(4, 1, 7), value(4, 1, 5))
        self.assertNotEqual(value(6, 2, 7), value(6, 2, 5))
        # Back at the first commit, the first tick has its first results.
        first = [line for line in steps[0] if line.startswith("0 ")]
        self.assertEqual([line for line in steps[13] if line.startswith("0 ")], first)
        for outcome in ("same_cause", "new_provenance", "replaced", "suspended", "ran"):
            self.assertIn(f" {outcome}\n", text)


if __name__ == "__main__":
    unittest.main()
