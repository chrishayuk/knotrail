"""Trying one formula in place of another, and what may be said about it."""

import tempfile
import unittest
from unittest import mock

import knotrail as kt
from knotrail import Graph


def bill():
    """x * 2 + z, with x and z at three ticks."""
    graph = Graph()
    x, z = graph.input("x"), graph.input("z")
    twice = (x * 2).named("twice")
    total = twice + z
    for number in (1, 2, 3):
        graph.observe(x=number, z=10)
    return graph, x, z, twice, total


class Attempts(unittest.TestCase):
    def setUp(self):
        self.graph, self.x, self.z, self.twice, self.total = bill()
        self.graph.commit()
        self.was = self.state()

    def state(self):
        graph = self.graph
        return (graph.session.commit, len(graph), graph.is_edited,
                [graph.session.result(tick, node.id) for tick in range(graph.ticks)
                 for node in graph.nodes])

    def cases(self, *numbers):
        return [{self.x: number, self.z: 0} for number in numbers]

    def test_what_agrees_can_be_applied_and_keeps_its_place(self):
        attempt = self.graph.try_instead(self.twice, self.x + self.x, self.cases(1, -3, 0.1))
        self.assertEqual((attempt.verdict, str(attempt), attempt.missing),
                         ("same", "same in 3 of 3 cases tried", None))
        self.assertEqual([(case.before, case.after, case.is_same) for case in attempt.cases],
                         [(2, 2, True), (-6, -6, True), (0.2, 0.2, True)])
        self.assertEqual(attempt.cases[1].given, {self.x: -3, self.z: 0})
        self.assertEqual(self.state(), self.was)
        [two] = attempt.unused
        attempt.apply()
        self.assertEqual((str(self.twice), self.twice.name), ("x + x", "twice"))
        self.assertIs(self.graph["twice"], self.twice)
        self.assertEqual(self.graph.values(self.total), [12, 14, 16])
        self.assertEqual(two.number, 2)
        self.graph.remove(two)
        self.assertEqual(self.graph.run(self.total, x=5), 20)
        with self.assertRaisesRegex(kt.CannotReplace, "has changed"):
            attempt.apply()

    def test_what_passes_its_cases_can_fail_on_the_past(self):
        # x * x is x * 2 at 0 and 2, and the past has 1 and 3.
        attempt = self.graph.try_instead(self.twice, self.x * self.x, self.cases(0, 2))
        self.assertEqual(attempt.verdict, "same")
        with self.assertRaisesRegex(kt.CannotReplace, "at tick 0 .* twice is 2.0 and .* 1.0") as no:
            attempt.apply()
        said = no.exception
        self.assertEqual((said.tick, said.node, said.before, said.after), (0, self.twice, 2, 1))
        self.assertEqual(self.state(), self.was)
        self.assertGreater(self.graph.work.ran, 0)
        # Only the last tick shows it, and nothing but that.
        self.graph.change(0, x=0)
        self.graph.change(1, x=2)
        was = self.state()
        attempt = self.graph.try_instead(self.twice, self.x * self.x, self.cases(0, 2))
        with self.assertRaises(kt.CannotReplace) as no:
            attempt.apply()
        self.assertEqual((no.exception.tick, no.exception.before), (2, 6))
        self.assertEqual(self.state(), was)

    def test_the_past_is_looked_at_also_where_it_is_in_doubt(self):
        attempt = self.graph.try_instead(self.twice, self.x * self.x, self.cases(0, 2))
        with self.graph.on_demand():
            self.graph.change(0, x=0)
            self.graph.change(1, x=2)
            with self.assertRaises(kt.CannotReplace) as no:
                attempt.apply()
            self.assertEqual(no.exception.tick, 2)

    def test_a_past_that_is_refused_changes_nothing(self):
        self.graph.change(1, x=0)
        was = self.state()
        x = self.x
        attempt = self.graph.try_instead(self.twice, x * x * 2 / x, self.cases(1, 2))
        self.assertEqual(attempt.verdict, "same")
        with self.assertRaises(kt.OperationRefused):
            attempt.apply()
        self.assertEqual(self.state(), was)
        attempt = self.graph.try_instead(self.twice, x + x, self.cases(1, 2))
        self.graph.budget(operations=1)
        with self.assertRaises(kt.OutOfBudget):
            attempt.apply()
        self.graph.budget()
        self.assertEqual(self.state(), was)
        # If only the change itself is refused, and not the probe before it.
        with mock.patch.object(self.graph, "_follow", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                attempt.apply()
        self.assertEqual(self.state(), was)

    def test_a_difference_is_not_applied(self):
        attempt = self.graph.try_instead(self.twice, self.x + 3, self.cases(3, 3, 4))
        self.assertEqual((attempt.verdict, str(attempt)),
                         ("different", "same in 2 of 3 cases tried, different in case 2"))
        with self.assertRaisesRegex(kt.CannotReplace, "2 of 3"):
            attempt.apply()
        # One bit is a difference, and here it is the sign of a zero.
        attempt = self.graph.try_instead(self.twice, self.x + 0 + self.x, self.cases(1, -0.0))
        self.assertEqual((attempt.verdict, attempt.cases[0].is_same, attempt.cases[1].is_same),
                         ("different", True, False))
        self.assertEqual(self.state(), self.was)

    def test_too_little_evidence_is_not_agreement(self):
        def attempt(cases, **more):
            return self.graph.try_instead(self.twice, self.x + self.x, cases, **more)

        for tried in (attempt([]), attempt([{}]), attempt([*self.cases(1), {self.z: 1}])):
            self.assertEqual(tried.verdict, "not enough")
            self.assertRegex(str(tried), "^not enough: ")
            with self.assertRaisesRegex(kt.CannotReplace, "not enough"):
                tried.apply()
        few = attempt([{self.z: 1}, *self.cases(1)], needed=1)
        self.assertEqual((few.verdict, str(few)),
                         ("same", "same in 1 of 2 cases tried, case 0 waits for x"))
        self.assertEqual([case.is_same for case in few.cases], [None, True])
        self.assertEqual(few.cases[0][1:3] + few.cases[0][4:], (None, None, [self.x], [self.x]))
        few = attempt([{}, {}, *self.cases(1), {}], needed=1)
        self.assertEqual(str(few), "same in 1 of 4 cases tried, case 0 waits for x and 2 more wait")
        for needed, error in [(0, ValueError), (-1, ValueError), (True, TypeError), (1., TypeError)]:
            for cases in ([], [{}], self.cases(1)):
                with self.assertRaisesRegex(error, "needed"):
                    attempt(cases, needed=needed)
        self.graph.discard()
        self.assertEqual(self.state(), self.was)

    def test_the_graph_must_be_the_one_that_was_tried(self):
        def attempt():
            return self.graph.try_instead(self.twice, self.x + self.x, self.cases(1, 2))

        edited = attempt()
        self.graph.swap(self.total)
        with self.assertRaisesRegex(kt.CannotReplace, "has changed"):
            edited.apply()
        self.graph.commit()
        with self.assertRaisesRegex(kt.CannotReplace, "has changed"):
            edited.apply()
        # Another tick is no other graph, and is looked at as well.
        attempt_ = attempt()
        self.graph.observe(x=7, z=0)
        attempt_.apply()
        self.assertEqual(self.graph.value(self.twice), 14)

    def test_what_does_not_fit_is_refused(self):
        x, z, twice, total = self.x, self.z, self.twice, self.total
        graph = self.graph
        for said, old, new in [
                ("computes nothing", twice, lambda: x), ("has no operands", x, lambda: x + x),
                ("reads what it would replace", twice, lambda: twice + 0),
                ("has a name", total, lambda: twice)]:
            with self.assertRaisesRegex(ValueError, said):
                graph.try_instead(old, new(), self.cases(1))
            graph.discard()
        with self.assertRaises(ValueError):
            graph.try_instead(twice, x + x, [{total: 1}])
        graph.discard()
        for new in (lambda: x * z, lambda: x + graph.parameter("a")):
            with self.assertRaises(kt.Misfit) as no:
                graph.try_instead(twice, new(), self.cases(1))
            self.assertEqual(no.exception.what, "input")
        with self.assertRaises(kt.OperationRefused) as no:
            graph.try_instead(twice, x * x * 2 / x, self.cases(1, 0))
        self.assertIsInstance(no.exception.__cause__, ZeroDivisionError)
        self.assertEqual(graph.values(total), [12, 14, 16])

    def test_what_others_use_stays_in_the_graph(self):
        graph, x = self.graph, self.x
        square = x * x
        other = square + 1
        # The part did not read it, so the replacement may not either.
        with self.assertRaises(kt.Misfit):
            graph.try_instead(self.twice, square / x + x, self.cases(1, 2))
        self.assertEqual(graph.values(other), [2, 5, 10])
        # An operation that is in the graph already.
        again = x + x
        graph.commit()
        graph.try_instead(self.twice, again, self.cases(1)).apply()
        self.assertEqual((graph.value(again), graph.values(self.total)), (6, [12, 14, 16]))

    def test_cases_are_ticks_of_an_empty_history(self):
        graph = Graph()
        x, a = graph.input("x"), graph.parameter("a", 1)
        y = a * x
        graph.observe(x=1, a=5)
        attempt = graph.try_instead(y, x * a, [{x: 2}, {x: 2, a: 3}, {x: 2}])
        self.assertEqual([case.before for case in attempt.cases], [2, 6, 6])
        attempt.apply()
        self.assertEqual((str(y), graph.values(y)), ("x * a", [5]))

    def test_waiting_for_the_same_inputs_is_no_difference(self):
        graph = Graph()
        x, z = graph.input("x"), graph.input("z")
        y = ((x + 1) * 2).named("y")
        total = y + z
        for given in ({x: 1}, {}, {z: 1}, {x: 3, z: 1}):
            graph.observe(given)
        attempt = graph.try_instead(y, (1 + x) * 2, [{x: 1}, {x: 5}])
        attempt.apply()
        self.assertEqual((str(y), graph.values(y)), ("(1 + x) * 2", [4, None, None, 8]))
        self.assertEqual(graph.values(total), [None, None, None, 9])
        self.assertEqual(graph.waits_for(total, 1), [x, z])

    def test_waiting_for_others_is_a_difference(self):
        def fresh(*history):
            graph = Graph()
            x, z = graph.input("x"), graph.input("z")
            y = (x + z - z).named("y")
            for given in history:
                graph.observe({name: 1 for name in given})
            return graph, x, z, y

        for history, tick, before, after, said in [
                (["xz", "x"], 1, None, 1, "y waits for z and would be 1.0"),
                (["xz", ""], 1, None, None, "y waits for x and z and would wait for x"),
                (["xz", "z"], None, None, None, None)]:
            graph, x, z, y = fresh(*history)
            attempt = graph.try_instead(y, x * 1, [{x: 1, z: 1}])
            if said is None:  # Both wait for x and nothing else.
                attempt.apply()
                self.assertEqual(str(y), "x * 1")
                continue
            with self.assertRaisesRegex(kt.CannotReplace, f"at tick 1 of the history, {said}") as no:
                attempt.apply()
            self.assertEqual((no.exception.tick, no.exception.node), (tick, y))
            self.assertEqual((no.exception.before, no.exception.after), (before, after))
            self.assertEqual(str(y), "x + z - z")
        # The same among the cases.
        graph, x, z, y = fresh("xz")
        for case, said in [({x: 1}, "it waits for z and would be 1.0"),
                           ({}, "it waits for x and z and would wait for x")]:
            attempt = graph.try_instead(y, x * 1, [{x: 1, z: 1}, case], needed=1)
            self.assertEqual((attempt.verdict, attempt.cases[1].is_same), ("different", False))
            self.assertEqual(str(attempt),
                             f"same in 1 of 2 cases tried, different in case 1, where {said}")
        # And one that would wait where there is a value.
        graph = Graph()
        x, z = graph.input("x"), graph.input("z")
        y, both = (x * 2).named("y"), x + z
        graph.observe(x=1, z=1)
        with self.assertRaises(kt.Misfit):
            graph.try_instead(y, x + both - z, [{x: 1, z: 1}])

    def test_a_value_put_in_place_does_not_hide_the_past(self):
        graph, x = self.graph, self.x
        for tick, value in enumerate((2, 4, 6)):
            graph.change(tick, {self.twice: value})
        attempt = graph.try_instead(self.twice, x * x, self.cases(0, 2))
        was = self.state()
        with self.assertRaisesRegex(kt.CannotReplace, "of twice at ticks 0, 1 and 2,") as no:
            attempt.apply()
        self.assertRegex(str(no.exception), "restore")
        self.assertEqual((no.exception.tick, no.exception.node), (0, self.twice))
        self.assertEqual(self.state(), was)
        graph.restore(0, self.twice)
        graph.restore(2, self.twice)
        # Now a tick that can be compared differs, and that is said first.
        with self.assertRaisesRegex(kt.CannotReplace, "at tick 0 .* is 2.0 and would be 1.0"):
            attempt.apply()
        # In a fork without the values, what does agree can be applied.
        fork = graph.fork()
        for one in (graph, fork):
            attempt = one.try_instead(one["twice"], one["x"] + one["x"], [{one["x"]: 1, one["z"]: 1}])
            if one is fork:
                fork.restore(1, fork["twice"])
                attempt.apply()
                self.assertEqual(str(fork["twice"]), "x + x")
            else:
                with self.assertRaisesRegex(kt.CannotReplace, "at tick 1,"):
                    attempt.apply()

    def test_a_value_put_inside_the_part_counts_if_it_hides(self):
        def fresh(new):
            graph = Graph()
            x = graph.input("x")
            inner = (x * 2).named("inner")
            y = (inner + 1).named("y")
            graph.observe(x=1)
            graph.observe(x=2)
            return graph, inner, y, graph.try_instead(y, new(x), [{x: 1}])

        # y = x * x + 2 is 3 and 6, and x * 2 + 1 is 3 and 5.
        graph, inner, y, attempt = fresh(lambda x: x * x + 2)
        graph.change(1, {inner: 5})
        self.assertEqual(graph.values(y), [3, 6])
        with self.assertRaisesRegex(kt.CannotReplace, "in place of inner at tick 1.* tick 1") as no:
            attempt.apply()
        self.assertEqual((no.exception.tick, no.exception.node), (1, y))
        self.assertEqual(graph.values(y), [3, 6])
        # It shows by itself.
        graph.change(1, {inner: 50})
        with self.assertRaisesRegex(kt.CannotReplace, "at tick 1 .*51.0 and would be 6.0"):
            attempt.apply()
        # A mode in which little is computed, and a value that covers a division by zero.
        graph, inner, y, attempt = fresh(lambda x: x + x + 1)
        graph.set_operands(inner, graph["x"], graph["x"])
        with graph.on_demand():
            graph.change(1, {inner: 4})
            attempt = graph.try_instead(y, 1 + graph["x"] * graph["x"], [{"x": 1}])
            attempt.apply()
            self.assertEqual(graph.values(y), [2, 5])
        graph = Graph()
        x, z = graph.input("x"), graph.input("z")
        inner = (6 / x).named("inner")
        y = (inner * 0 + z).named("y")
        graph.observe(x=1, z=1)
        graph.observe(x=2, z=1)
        graph.change(1, {inner: 3})
        graph.change(1, x=0)
        attempt = graph.try_instead(y, 0 * z + z, [{x: 3, z: 2}])
        with self.assertRaisesRegex(kt.CannotReplace, "in place of inner at tick 1, and without"):
            attempt.apply()
        # It hides nothing.
        graph, inner, y, attempt = fresh(lambda x: x + x + 1)
        graph.change(1, {inner: 4})
        attempt.apply()
        self.assertEqual((str(y), graph.values(y)), ("x + x + 1", [3, 5]))

    def test_a_replacement_is_saved_like_any_edit(self):
        self.graph.try_instead(self.twice, self.x + self.x, self.cases(1)).apply()
        with tempfile.TemporaryDirectory() as path:
            self.graph.save(path)
            again = Graph.open(path)
            self.assertEqual((str(again["twice"]), again.value(again["twice"], 2)), ("x + x", 6))

    def test_an_operation_cannot_use_the_store_that_is_tried_on(self):
        store = kt.Store()
        tip = store.commit([kt.PutNode(1, kt.Declaration("A"))])
        is_nosy = False

        def run(_call):
            return str(len(store.nodes(tip)) if is_nosy else 1).encode()

        session = kt.Session(store, tip, kt.Operations(bytes(32), run))
        session.observe()
        change = [kt.PutNode(1, kt.Declaration("B"))]
        tried = session.trial([1], change, [{}, {}], [1], 2)
        self.assertEqual((tried.verdict, tried.seen), ("accepted", [{1: (b"1", b"1")}] * 2))
        is_nosy = True
        with self.assertRaises(kt.OperationRefused) as no:
            session.trial([1], change, [{}], [1], 1)
        self.assertIsInstance(no.exception.__cause__, kt.Busy)
        self.assertEqual(len(store.nodes(tip)), 1)
        self.assertEqual(session.revise(tried.commit)[0].node, 1)


if __name__ == "__main__":
    unittest.main()
