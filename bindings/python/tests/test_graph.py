"""The arithmetic of `Graph`: building, running, editing and history."""

import math
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest

import knotrail as kt
from knotrail import Graph


def line():
    graph = Graph()
    x = graph.input("x")
    return graph, x, 3 * x + 7


def counts(graph):
    return graph.work.examined, graph.work.ran


def bits(value):
    return struct.pack(">d", value).hex()


class Building(unittest.TestCase):
    def test_five_lines_run_and_only_what_changed_runs_again(self):
        graph, _, y = line()
        self.assertEqual((graph.run(y, x=10), counts(graph)), (37, (5, 5)))
        self.assertEqual((graph.run(y, x=20), counts(graph)), (67, (3, 2)))
        graph.swap(y)
        self.assertEqual((graph.run(y), counts(graph)), (67, (1, 1)))
        self.assertEqual(str(y), "7 + 3 * x")
        graph.set_number(y.operands[0], 8)
        self.assertEqual((graph.run(y), counts(graph)), (68, (2, 2)))
        self.assertEqual((graph.run(y), counts(graph)), (68, (0, 0)))
        self.assertEqual([(event.tick, event.node, event.outcome) for event in graph.work.events],
                         [])

    def test_operands_stay_in_order(self):
        graph, x, _ = line()
        z = graph.input("z")
        for node, expected in [
                (x - z, 5.0), (z - x, -5.0), (x / z, 2.0), (1 - x, -9.0), (x - 1, 9.0),
                (1 / x, 0.1), (x / 4, 2.5), (-x, -10.0), (x * z, 50.0), (2 + x, 12.0)]:
            with self.subTest(str(node)):
                self.assertEqual(graph.run(node, x=10, z=5), expected)
        self.assertEqual([one.name for one in (z - x).operands], ["z", "x"])
        self.assertEqual([one.name for one in (x + x).operands], ["x", "x"])
        self.assertEqual((x + z) is (x + z), False)

    def test_a_formula_has_the_brackets_that_matter(self):
        graph, x, _ = line()
        z = graph.input("z")
        for node, expected in [
                (x - (z - 1), "x - (z - 1)"), (x - z - 1, "x - z - 1"),
                ((x + z) * 2, "(x + z) * 2"), (x / (z / 2), "x / (z / 2)"),
                (-(x + z), "-(x + z)"), (x - -z, "x - (-z)"), (x * -1.5, "x * (-1.5)"),
                (x + (z + 1), "x + (z + 1)"), (0.1 + x, "0.1 + x")]:
            self.assertEqual(str(node), expected)
        for _ in range(100):
            x = x + x
        self.assertLess(len(str(x)), 2000)

    def test_mistakes_are_refused_by_name_and_change_nothing(self):
        graph, x, y = line()
        graph.run(y, x=1)
        other, theirs, _ = line()
        before = len(graph)
        for expected, said, run in [
                (ValueError, "another graph", lambda: x + theirs),
                (ValueError, "another graph", lambda: graph.run(theirs, x=1)),
                (kt.UnknownName, "names are: x", lambda: graph.run(y, z=1)),
                (kt.UnknownName, "names are: x", lambda: graph["z"]),
                (ValueError, "already", lambda: graph.input("x")),
                (ValueError, "computed", lambda: graph.run(y, {y: 1})),
                (ValueError, "twice", lambda: graph.run(y, {x: 1}, x=2)),
                (ValueError, "no 64-bit float", lambda: graph.run(y, x=2 ** 53 + 1)),
                (ValueError, "no 64-bit float", lambda: x + 10 ** 400),
                (ValueError, "finite", lambda: x + math.inf),
                (ValueError, "finite", lambda: graph.parameter("p", math.nan)),
                (TypeError, "bool", lambda: graph.run(y, x=True)),
                (TypeError, "str", lambda: graph.run(y, x="1")),
                (TypeError, "", lambda: x + "1"), (TypeError, "", lambda: x ** 2),
                (TypeError, "", lambda: x + True),
                (TypeError, "neither true nor false", lambda: x and y),
                (TypeError, "only once they have run", lambda: x < 1),
                (TypeError, "only once they have run", lambda: 1 >= x),
                (TypeError, "expression", lambda: graph.run("y")),
                (ValueError, "reads", lambda: graph.remove(x)),
                (ValueError, "no operands", lambda: graph.swap(x)),
                (ValueError, "no number", lambda: graph.set_number(y, 1)),
                (ValueError, "reads 2", lambda: graph.set_operands(y, x))]:
            with self.subTest(said):
                with self.assertRaisesRegex(expected, said):
                    run()
        self.assertEqual((len(graph), graph.is_edited, graph.value(y)), (before, False, 10))
        self.assertEqual(len(other), 5)

    def test_edits_wait_and_can_be_discarded(self):
        graph, x, y = line()
        graph.run(y, x=2)
        z = y * x
        graph.set_operands(y, y.operands[0], x)
        self.assertTrue(graph.is_edited)
        graph.discard()
        self.assertFalse(graph.is_edited)
        self.assertEqual((str(y), graph.value(y)), ("3 * x + 7", 13))
        with self.assertRaisesRegex(ValueError, "removed or discarded"):
            graph.value(z)
        graph.swap(y)
        graph.swap(y)
        self.assertFalse(graph.is_edited)
        z = y * x
        self.assertEqual(graph.value(z), 26)
        graph.remove(z)
        graph.commit()
        self.assertEqual(len(graph), 5)

    def test_a_refused_edit_stays_until_it_is_mended(self):
        graph, x, y = line()
        graph.run(y, x=0)
        inverse = 1 / x
        with self.assertRaises(kt.OperationRefused) as caught:
            graph.value(inverse)
        self.assertIsInstance(caught.exception.__cause__, ZeroDivisionError)
        self.assertEqual((caught.exception.node, caught.exception.tick), (inverse.id, 0))
        self.assertTrue(graph.is_edited)
        graph.set_operands(inverse, 1, y)
        self.assertEqual(graph.value(inverse), 1 / 7)
        graph.set_operands(y.operands[0], 3, inverse)
        with self.assertRaises(kt.Cycle):
            graph.commit()
        graph.discard()
        self.assertEqual((graph.value(y), graph.value(inverse)), (7, 1 / 7))


class Numbers(unittest.TestCase):
    def test_special_floats_go_through_as_ieee_754_says(self):
        graph, x, y = line()
        half = x * 0.5
        for given, expected in [(math.inf, math.inf), (-math.inf, -math.inf), (1e308, 5e307),
                                (5e-324, 0.0), (-0.0, -0.0)]:
            self.assertEqual(bits(graph.run(half, x=given)), bits(expected))
        self.assertEqual(graph.run(x * x, x=1e200), math.inf)
        # Whichever NaN comes in, one comes out, and it does not run again.
        odd = struct.unpack(">d", bytes.fromhex("fff8000000000123"))[0]
        self.assertEqual(bits(graph.run(y, x=odd)), "7ff8000000000000")
        graph.run(y, x=math.nan)
        self.assertEqual(graph.work.ran, 0)

    def test_dividing_by_zero_refuses_the_whole_change(self):
        graph = Graph()
        x, z = graph.input("x"), graph.input("z")
        quotient = x / z
        graph.run(quotient, x=1, z=2)
        with self.assertRaises(kt.OperationRefused):
            graph.run(quotient, x=5, z=0)
        self.assertEqual([graph.value(node) for node in (x, z, quotient)], [1, 2, 0.5])
        with self.assertRaises(kt.OperationRefused):
            graph.observe(x=1, z=0.0)
        self.assertEqual(graph.ticks, 1)

    def test_values_that_belong_together_are_changed_together(self):
        graph = Graph()
        x, z = graph.input("x"), graph.input("z")
        inverse = 1 / (x - z)
        graph.run(inverse, x=1, z=2)
        # One after the other this would divide by zero on the way.
        self.assertEqual(graph.run(inverse, x=2, z=3), -1)
        self.assertEqual(counts(graph), (4, 1))
        for _ in range(2):
            with self.assertRaises(kt.OperationRefused):
                graph.run(inverse, x=5, z=5)
            self.assertEqual([graph.value(node) for node in (x, z, inverse)], [2, 3, -1])
        graph.restore(0, x, z)
        self.assertEqual([graph.value(node) for node in (x, z, inverse)], [1, 2, -1])


class Time(unittest.TestCase):
    def test_a_missing_input_is_waited_for(self):
        graph, x, y = line()
        z = y + graph.input("z")
        with self.assertRaises(kt.Waiting) as caught:
            graph.run(z, x=1)
        self.assertEqual((caught.exception.inputs, caught.exception.tick), ([graph["z"]], 0))
        self.assertEqual((graph.value(y), graph.waits_for(y)), (10, []))
        self.assertEqual(graph.run(z, z=5), 15)
        # At the next tick it has to be given again.
        graph.observe(x=2)
        self.assertEqual((graph.values(z), graph.waits_for(z)), ([15, None], [graph["z"]]))

    def test_a_parameter_stays_until_it_is_given(self):
        graph = Graph()
        x, a = graph.input("x"), graph.parameter("a", 2)
        y = a * x
        for given in ({"x": 1}, {x: 2, a: 5}, {"x": 3}, {"x": 4}):
            graph.observe(given)
        self.assertEqual(graph.values(y), [2, 10, 15, 20])
        graph.change(2, a=7)
        self.assertEqual(graph.values(y), [2, 10, 21, 28])
        graph.restore(2, a)
        self.assertEqual(graph.values(y), [2, 10, 15, 20])
        graph.set_number(a, 3)
        self.assertEqual(graph.values(y), [3, 10, 15, 20])

    def test_any_result_can_be_replaced_and_restored(self):
        graph, x, y = line()
        times = y.operands[0]
        graph.run(y, x=1)
        graph.change(0, {times: 100})
        self.assertEqual(graph.value(y), 107)
        graph.run(y, x=2)
        self.assertEqual(graph.value(y), 107)
        graph.restore(0, times)
        self.assertEqual(graph.value(y), 13)
        with self.assertRaises(kt.Absent):
            graph.change(1, x=5)

    def test_a_probe_leaves_no_trace(self):
        graph, x, y = line()
        for value in (1, 2, 3):
            graph.observe(x=value)
        held = [graph.result(node, tick) for node in graph.nodes for tick in range(3)]
        found = graph.probe(y, x=10, tick=1)
        self.assertEqual((found.value, found.work.examined, found.work.ran), (37, 3, 2))
        self.assertEqual([(change.tick, change.node, change.before, change.after)
                          for change in found.changes],
                         [(1, x, 2, 10), (1, y.operands[0], 6, 30), (1, y, 13, 37)])
        self.assertEqual(graph.probe(y, x=20, tick=3).value, 67)
        self.assertIsNone(graph.probe(y, tick=3).value)
        with self.assertRaises(kt.Absent):
            graph.probe(y, x=20, tick=4)
        self.assertEqual(held, [graph.result(node, tick) for node in graph.nodes
                                for tick in range(3)])
        self.assertEqual(graph.ticks, 3)

    def test_on_demand_only_what_is_read_runs(self):
        graph, x, y = line()
        for value in range(10):
            graph.observe(x=value)
        with graph.on_demand():
            for tick in range(10):
                graph.change(tick, x=50 + tick)
                self.assertEqual(graph.work.ran, 0)
            self.assertEqual(graph.value(y, 9), 184)
        self.assertEqual((graph.work.ran, graph.values(y)),
                         (18, [3 * x + 7 for x in range(50, 60)]))
        with self.assertRaises(KeyError):
            with graph.on_demand():
                graph.change(3, x=2)
                raise KeyError
        self.assertEqual(graph.value(y, 3), 13)


class Histories(unittest.TestCase):
    def test_a_saved_history_goes_on(self):
        graph, x, y = line()
        for value in (1, 2):
            graph.observe(x=value)
        with tempfile.TemporaryDirectory() as path:
            graph.save(path)
            again = Graph.open(path)
            self.assertEqual((again.values(again["x"]), len(again)), ([1, 2], 5))
            self.assertEqual(again.work.ran, 0)
            again.observe(x=3)
            graph.swap(y)
            graph.save(path, "swapped")
            again.save(path, "longer")
            self.assertEqual(Graph.histories(path), ["longer", "main", "swapped"])
            self.assertEqual([Graph.open(path, name).ticks for name in Graph.histories(path)],
                             [3, 2, 2])
            self.assertEqual(str(Graph.open(path, "swapped").nodes[4]), "7 + 3 * x")
            with self.assertRaises(FileExistsError):
                line()[0].save(path)
            with self.assertRaisesRegex(LookupError, "longer, main, swapped"):
                Graph.open(path, "other")

    def test_a_fork_shares_the_past_and_nothing_else(self):
        graph, x, y = line()
        for value in (1, 2):
            graph.observe(x=value)
        other = graph.fork()
        other.change(0, x=5)
        other.swap(other.nodes[4])
        other.observe(x=3)
        self.assertEqual((graph.values(y), str(y)), ([10, 13], "3 * x + 7"))
        self.assertEqual(other.values(other.nodes[4]), [22, 13, 16])


class Shared(unittest.TestCase):
    """Two graphs that have opened one history."""

    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.path = made.name
        graph, _, y = line()
        y.named("y")
        graph.run(y, x=1)
        graph.save(self.path)
        self.first, self.second = Graph.open(self.path), Graph.open(self.path)

    def kept(self, name="main"):
        graph = Graph.open(self.path, name)
        return graph.ticks, graph.value(graph["y"])

    def test_one_graph_can_save_again_and_again(self):
        for x in range(4):
            self.first.observe(x=x)
            self.first.save(self.path)
            self.first.save(self.path)
        self.first.swap(self.first["y"])
        self.first.save(self.path)
        self.first.change(0, x=9)
        self.first.save(self.path)
        self.assertEqual(self.kept(), (5, 16))

    def test_ticks_that_somebody_else_saved_are_not_lost(self):
        for x in range(5):
            self.first.observe(x=x)
        self.first.save(self.path)
        self.second.observe(x=100)
        with self.assertRaisesRegex(kt.HistoryChanged, "somebody else saved main"):
            self.second.save(self.path)
        self.assertEqual(self.kept(), (6, 19))
        # Refused again, and under another name it is kept.
        with self.assertRaises(kt.HistoryChanged):
            self.second.save(self.path)
        self.second.save(self.path, "mine")
        self.assertEqual((self.kept(), self.kept("mine")), ((6, 19), (2, 307)))
        # The first one goes on with its own.
        self.first.observe(x=7)
        self.first.save(self.path)
        self.assertEqual((self.kept(), self.kept("mine")), ((7, 28), (2, 307)))
        # Under the other name there is a copy, which goes on by itself.
        with self.assertRaises(FileExistsError):
            self.second.save(self.path, "mine")

    def test_a_value_changed_by_somebody_else_counts_too(self):
        self.first.run(self.first["y"], x=5)
        self.first.save(self.path)
        with self.assertRaises(kt.HistoryChanged):
            self.second.save(self.path)
        self.assertEqual(self.kept(), (1, 22))

    def test_a_graph_changed_by_somebody_else_stays(self):
        self.first.swap(self.first["y"])
        self.first.observe(x=2)
        self.first.save(self.path)
        # Without a change of its graph, and then with one.
        for _ in range(2):
            self.second.observe(x=3)
            with self.assertRaisesRegex(kt.HistoryChanged, "does not come from it"):
                self.second.save(self.path)
            self.second.set_number(self.second["y"].operands[1], 8)
        self.assertEqual(self.kept(), (2, 13))
        self.assertEqual(str(Graph.open(self.path)["y"]), "7 + 3 * x")

    def test_another_process_counts_too(self):
        program = ("import sys, knotrail\n"
                   "graph = knotrail.Graph.open(sys.argv[1])\n"
                   "if sys.argv[2] == 'graph': graph.swap(graph['y'])\n"
                   "graph.observe(x=2)\n"
                   "graph.save(sys.argv[1])\n")
        for what, said in [("ticks", "somebody else saved"), ("graph", "does not come from")]:
            mine = Graph.open(self.path)
            subprocess.run([sys.executable, "-c", program, self.path, what], check=True)
            before = self.kept()
            mine.observe(x=50)
            with self.assertRaisesRegex(kt.HistoryChanged, said):
                mine.save(self.path)
            self.assertEqual(self.kept(), before)


class Finding(unittest.TestCase):
    def test_a_read_that_computes_is_a_call_of_its_own(self):
        graph, x, y = line()
        z = y * 2
        with graph.on_demand():
            graph.observe(x=1)
            graph.observe(x=2)
            self.assertEqual(counts(graph), (0, 0))
            seen = []
            for node, tick in [(y, 0), (z, 0), (z, 0), (y, 0), (z, 1)]:
                graph.value(node, tick)
                seen.append(counts(graph))
            # The third and the fourth find what is there.
            self.assertEqual(seen[1:4], [seen[1]] * 3)
            self.assertEqual(seen[1][1], 2)
            self.assertNotEqual(seen[0], seen[1])
            work = graph.work
            graph.value(z, 1)
            self.assertIs(graph.work, work)
            # Reading belongs to the call that began it.
            graph.observe(x=3)
            graph.values(z)
            self.assertEqual(graph.work.ran, 4)
            graph.run(z, x=4)
            self.assertEqual(graph.work.ran, 3)

    def test_a_name_is_given_where_the_expression_is_made(self):
        graph, x, y = line()
        z = (y - x).named("z")
        self.assertEqual((graph["z"] is z, z.name, z.operation), (True, "z", "Subtract"))
        self.assertEqual(str(z * 2), "z * 2")
        for taken in ("x", "z"):
            with self.assertRaisesRegex(ValueError, "already"):
                (x + 1).named(taken)
        self.assertIs(graph["z"], z)

    def test_a_default_is_for_waiting_and_nothing_else(self):
        graph, x, y = line()
        inverse = 1 / x
        graph.observe()
        graph.observe(x=2)
        self.assertIsNone(graph.value(y, 0, default=None))
        self.assertEqual(graph.value(y, 0, default=5), 5)
        self.assertEqual((graph.value(y, 1, default=None), graph.value(y, default=0)), (13, 13))
        with self.assertRaises(kt.Waiting):
            graph.value(y, 0)
        other = line()[2]
        for expected, node, tick in [
                (kt.Absent, y, 2), (ValueError, y, -1), (ValueError, other, 0)]:
            with self.assertRaises(expected):
                graph.value(node, tick, default=None)
        with graph.on_demand():
            graph.change(1, x=0)
            with self.assertRaises(kt.OperationRefused):
                graph.value(inverse, 1, default=None)
            graph.budget(operations=1)
            with self.assertRaises(kt.OutOfBudget):
                graph.value(y, 1, default=None)
            graph.budget()
            graph.change(1, x=1)
        graph.remove(inverse)
        with self.assertRaisesRegex(ValueError, "removed"):
            graph.value(inverse, 1, default=None)

    def test_a_fork_finds_an_expression_that_neither_has_changed(self):
        graph, x, y = line()
        gone = x * 9
        graph.run(y, x=1)
        graph.remove(gone)
        fork = graph.fork()
        self.assertEqual((fork.value(fork[y]), str(fork[x])), (10, "x"))
        times, seven = y.operands
        # Both add an operation. The numbers are the same and the operations are not.
        mine, its = x + 1, fork[x] + 2
        self.assertEqual(mine.id, its.id)
        for node, said in [(mine, "after the fork"), (gone, "removed or discarded")]:
            with self.assertRaisesRegex(ValueError, said):
                fork[node]
        with self.assertRaisesRegex(ValueError, "no fork"):
            graph[fork[y]]
        fork.swap(fork[y])
        graph.set_number(seven, 8)
        for node in (y, seven):
            with self.assertRaisesRegex(ValueError, "changed or removed"):
                fork[node]
        self.assertEqual(fork[times].id, times.id)
        with self.assertRaisesRegex(ValueError, "another graph"):
            fork.value(times)


class Limits(unittest.TestCase):
    def test_values_marked_on_demand_are_all_there_or_none(self):
        graph, x, y = line()
        z = graph.input("z")
        total = y + z
        for _ in range(300):
            graph.observe(x=0, z=0)
        session, places = graph.session, [(0, x.id), (0, z.id)]

        def given():
            return [graph.value(node, 0) for node in (x, z, total)]

        with graph.on_demand():
            # The engine refuses the second one.
            for second, refusal in [((0, 999, 5.0), kt.Absent), ((300, z.id, 5.0), kt.Absent)]:
                with self.assertRaises(refusal):
                    session.replace([(0, x.id, 5.0), second])
                self.assertEqual(given(), [0, 0, 7])
            # What was replaced before stays so.
            graph.change(0, {x: 1, z: 1})
            with self.assertRaises(kt.Absent):
                session.replace([(0, x.id, 5.0), (0, 999, 5.0)])
            self.assertEqual(given(), [1, 1, 11])
            # Whatever a bound allows.
            for reads in range(20):
                session.configure(physical=kt.Amounts(reads=reads))
                try:
                    session.replace([(*place, 2.0) for place in places])
                    expected = [2, 2, 15]
                except kt.OutOfBudget:
                    expected = [1, 1, 11]
                session.configure(physical=kt.Amounts())
                self.assertEqual(given(), expected)
                graph.change(0, {x: 1, z: 1})
            self.assertGreater(self.stopped(graph, {x: 3, z: 3}, {x: 1, z: 1}, given), 0)

    def stopped(self, graph, new, old, given):
        """Stop at any moment, many times. Returns how many changes were stopped."""
        is_stopping, is_done, count, tries = threading.Event(), threading.Event(), 0, 0

        def stop():
            while not is_done.is_set():
                graph.stop()
                is_stopping.set()

        # On a fast machine a change can be over before any stop meets it.
        latest = time.monotonic() + 60
        while tries < 300 or not count and time.monotonic() < latest:
            tries += 1
            thread = threading.Thread(target=stop, daemon=True)
            is_stopping.clear()
            is_done.clear()
            thread.start()
            is_stopping.wait()
            try:
                graph.change(0, new)
                expected = [3, 3, 19]
            except kt.Stopped:
                count += 1
                expected = [1, 1, 11]
            is_done.set()
            thread.join()
            self.assertEqual(given(), expected)
            graph.change(0, old)
        return count

    def test_a_change_beyond_a_limit_is_refused_whole(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.budget(operations=2)
        with self.assertRaises(kt.OutOfBudget):
            graph.run(y, x=2)
        self.assertEqual((graph.value(x), graph.value(y)), (1, 10))
        graph.budget(operations=3)
        self.assertEqual(graph.run(y, x=2), 13)
        with self.assertRaises(kt.TooManyOperations):
            small = Graph(limit=4)
            small.run(3 * small.input("x") + 7, x=1)

    def test_stop_ends_a_change_from_another_thread(self):
        graph = Graph()
        y = graph.input("x")
        for _ in range(3000):
            y = y + 1
        graph.run(y, x=1)
        is_done = threading.Event()

        def stop():
            # Again and again, since one that comes between two changes is lost.
            while not is_done.wait(0.001):
                graph.stop()

        thread = threading.Thread(target=stop, daemon=True)
        thread.start()
        try:
            with self.assertRaises(kt.Stopped):
                graph.run(y, x=2)
        finally:
            is_done.set()
            thread.join()
        self.assertEqual(graph.value(y), 3001)


if __name__ == "__main__":
    unittest.main()
