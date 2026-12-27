"""Falling back to another method, as docs/bindings.md describes it."""

import math
import os
import struct
import tempfile
import unittest

import knotrail as kt

NUMBER = struct.Struct("<d")
VERSION = kt.pin(b"prices 1")
FAST, EXACT = kt.pin(b"sum: left to right, binary64"), kt.pin(b"sum: rounded once, binary64")


class Lost(Exception):
    """The accelerator is gone."""


def operations(method, is_lost=False):
    def run(call):
        if call.node.label == "Price":
            return call.node.properties["is"]
        numbers = [given.value * given.use.weight for given in call.inputs]
        if call.node.label != "Sum":
            return numbers[0]
        if method == EXACT:
            return math.fsum(numbers)
        if is_lost:
            raise Lost
        total = 0.0
        for number in numbers:
            total += number
        return total

    return kt.Operations(
        VERSION, run, methods={"Sum": method}, roles={"AMOUNT": kt.Role(value_only=True)},
        encode=NUMBER.pack, decode=lambda raw: NUMBER.unpack(raw)[0])


class Methods(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.saved = os.path.join(temporary.name, "saved")
        self.store = kt.Store.create(os.path.join(temporary.name, "graphs"))
        self.addCleanup(self.store.close)

    def graph(self, *prices):
        """5 sums the prices, 6 reads its history and 7 only its value."""
        edits = [kt.PutNode(number, kt.Declaration("Price", {"is": price}))
                 for number, price in enumerate(prices, 1)]
        edits += [kt.PutNode(number, kt.Declaration(label))
                  for number, label in ((5, "Sum"), (6, "Audit"), (7, "Copy"))]
        edits.append(kt.SetRow(5, [kt.Use(number, number) for number in range(1, len(prices) + 1)]))
        edits += [kt.SetRow(6, [kt.Use(10, 5)]), kt.SetRow(7, [kt.Use(11, 5, "AMOUNT")])]
        return self.store.commit(edits, branch=str(len(self.store.heads())))

    def fall_back(self, commit):
        """What ran, and the sum with its cause before and after."""
        with kt.Session(self.store, commit, operations(FAST)) as fast:
            fast.observe()
            before = fast.result(0, 5)
            fast.save(self.saved, "prices")
        with kt.Session.resume(self.store, self.saved, "prices", operations(EXACT)) as exact:
            events = exact.settle()
            after = exact.result(0, 5)
            exact.save(self.saved, "prices")
        cold = kt.Session(self.store, commit, operations(EXACT))
        cold.observe()
        self.assertEqual(cold.result(0, 5), after)
        # Going back finds what the first method made, under its own cause.
        with kt.Session.resume(self.store, self.saved, "prices", operations(FAST, True)) as back:
            back.settle()
            self.assertEqual(back.result(0, 5), before)
        return [event.node for event in events if event.outcome == "ran"], before, after

    def test_another_method_has_another_cause_and_reuses_nothing_of_the_first(self):
        ran, before, after = self.fall_back(self.graph(0.1, 0.2, 0.3, 0.4 - 1.0))
        self.assertNotEqual(before.value, after.value)
        self.assertNotEqual(before.cause, after.cause)
        self.assertEqual(ran, [5, 6, 7])

    def test_equal_bits_still_have_another_cause(self):
        ran, before, after = self.fall_back(self.graph(1.0, 2.0, 4.0))
        self.assertEqual(before.value, after.value)
        self.assertNotEqual(before.cause, after.cause)
        self.assertEqual(ran, [5, 6])

    def test_a_lost_method_refuses_and_leaves_the_session_as_it_was(self):
        commit = self.graph(1.0, 2.0)
        with kt.Session(self.store, commit, operations(FAST, True)) as session:
            with self.assertRaises(kt.OperationRefused) as caught:
                session.observe()
            self.assertIsInstance(caught.exception.__cause__, Lost)
            self.assertEqual(session.ticks, 0)


if __name__ == "__main__":
    unittest.main()
