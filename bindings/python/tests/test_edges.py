"""What a `Graph` must keep to when it is interrupted, shared, moved or copied."""

import contextlib
import copy
import os
import pickle
import random
import shutil
import sys
import tempfile
import threading
import unittest
import weakref
from unittest import mock

import knotrail as kt
from knotrail import (
    Graph, _library, computation, edits, history, session, substitution, turns, work)

# At which lines to interrupt: every one, or fewer to save time.
STEP = int(os.environ.get("KNOTRAIL_INTERRUPT_EVERY", "7"))
OURS = {module.__file__ for module in (computation, history, session, substitution, work, edits, turns)}


def line(**limits):
    graph = Graph(**limits)
    x = graph.input("x")
    return graph, x, (3 * x + 7).named("y")


def is_ours(frame):
    code = frame.f_code
    if code.co_filename in OURS:
        return True
    # What the library calls is left out: ctypes loses an error raised there. So is
    # closing something that nobody holds, where Python does.
    is_call = code.co_filename == _library.__file__ and code.co_name in ("exchange", "call")
    while is_call and frame.f_code.co_filename == _library.__file__:
        frame = frame.f_back
    return is_call and frame.f_code.co_filename != weakref.__file__


def interrupted(at, do):
    """Do something, but interrupt it before the line that is number `at` among those
    that run in the package. Returns False if it ended before."""
    left = at

    def trace(frame, event, _):
        nonlocal left
        if not is_ours(frame):
            return None
        if event == "line":
            left -= 1
            if left == 0:
                raise KeyboardInterrupt
        return trace

    before = sys.gettrace()
    sys.settrace(trace)
    try:
        do()
    except KeyboardInterrupt:
        return True
    finally:
        sys.settrace(before)
    return False


class Directory(unittest.TestCase):
    def setUp(self):
        kept = tempfile.TemporaryDirectory()
        self.addCleanup(kept.cleanup)
        self.path = os.path.realpath(kept.name)
        self.addCleanup(os.chdir, os.getcwd())

    def at(self, *names):
        return os.path.join(self.path, *names)

    def made(self, name):
        os.mkdir(self.at(name))
        return self.at(name)


class Interrupts(Directory):
    """An interrupt can come between any two lines."""

    VALUES = {"3 * x + 7": 10, "3 * x + 100": 103, "x + x + x + 7": 10}

    def everywhere(self, build, do, check):
        at, self.count = 1 - STEP, 0
        while True:
            at += STEP
            self.count += 1
            with self.subTest(at=at):
                made = build()
                was_interrupted = interrupted(at, lambda: do(*made))
                check(*made)
            if not was_interrupted:
                self.assertGreater(at, 5)
                return

    def is_whole(self, graph, y):
        """What the graph says, what the engine follows and what is kept agree."""
        self.assertEqual(graph.value(y, 0), self.VALUES[str(y)])
        self.assertFalse(graph.is_edited)
        self.assertEqual(graph.session.commit, graph.commit())
        if self.count % 10:
            return  # Writing takes much longer than all the rest.
        path = tempfile.mkdtemp(dir=self.path)
        graph.save(path)
        again = Graph.open(path)
        self.assertEqual((again.values(again["y"]), str(again["y"])),
                         (graph.values(y), str(y)))
        shutil.rmtree(path)

    def edited(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.set_number(y.operands[1], 100)
        return graph, y

    def test_discarding_after_an_interrupted_commit(self):
        def check(graph, y):
            graph.discard()
            self.is_whole(graph, y)

        self.everywhere(self.edited, lambda graph, y: graph.commit(), check)

    def test_discarding(self):
        def check(graph, y):
            # All edits are there, or none.
            self.assertIn((str(y), graph.is_edited), [
                ("3 * x + 7", False), ("5 * x + 100", True)])
            graph.discard()
            self.is_whole(graph, y)

        def build():
            graph, y = self.edited()
            graph.set_number(y.operands[0].operands[0], 5)
            return graph, y

        self.everywhere(build, lambda graph, y: graph.discard(), check)

    def test_an_edit_is_there_or_not(self):
        def build():
            graph, x, y = line()
            spare = (y * 2).named("spare")
            graph.run(y, x=1)
            return graph, x, y, spare

        def check(graph, x, y, spare):
            self.assertIn(len(graph.nodes), (6, 7, 8, 9))
            named = [node.name for node in graph.nodes if node.name is not None]
            self.assertEqual(sorted(named), sorted(set(named)))
            self.assertEqual({name: graph[name].name for name in named},
                             {name: name for name in named})
            for node in graph.nodes:
                self.assertEqual(node.operation in ("Input", "Number", "Parameter"),
                                 not node.operands)
                str(node)
            for name in ("x", "y", "spare", "other", "p"):
                if name not in named:
                    graph.input(name)
            graph.observe({node: 1 for node in graph.nodes if node.operation == "Input"})
            if self.count % 10 == 1:
                self.is_kept(graph)

        for do in (lambda graph, x, y, spare: spare.named("other"),
                   lambda graph, x, y, spare: graph.remove(spare),
                   lambda graph, x, y, spare: graph.parameter("p", 1),
                   lambda graph, x, y, spare: graph.set_operands(spare, x, 5),
                   lambda graph, x, y, spare: graph.set_number(spare.operands[1], 5),
                   lambda graph, x, y, spare: x - 5):
            self.everywhere(build, do, check)

    def is_kept(self, graph):
        path = tempfile.mkdtemp(dir=self.path)
        graph.save(path)
        again = Graph.open(path)
        self.assertEqual([(node.id, str(node), node.name, again.values(node)) for node in again.nodes],
                         [(node.id, str(node), node.name, graph.values(node)) for node in graph.nodes])
        shutil.rmtree(path)

    def test_going_on_after_an_interrupted_commit(self):
        def check(graph, y):
            self.assertEqual(graph.run(y), 103)
            self.is_whole(graph, y)

        self.everywhere(self.edited, lambda graph, y: graph.commit(), check)

    def test_editing_after_an_interrupted_commit(self):
        def check(graph, y):
            graph.set_number(y.operands[1], 7)
            self.assertEqual(graph.run(y), 10)
            self.is_whole(graph, y)

        self.everywhere(self.edited, lambda graph, y: graph.commit(), check)

    def test_the_first_run(self):
        def build():
            graph, x, y = line()
            graph.budget(operations=5)
            return graph, y

        def check(graph, y):
            self.assertEqual(graph.run(y, x=1), 10)
            self.assertEqual(graph.ticks, 1)
            graph.budget(operations=2)
            with self.assertRaises(kt.OutOfBudget):
                graph.run(y, x=2)
            graph.budget()
            self.is_whole(graph, y)

        self.everywhere(build, lambda graph, y: graph.run(y, x=1), check)

    def test_an_observation_is_there_or_not(self):
        def build():
            graph, x, y = line()
            graph.run(y, x=1)
            return graph, y

        def check(graph, y):
            self.assertEqual(graph.values(y), [10, 13][:graph.ticks])
            self.is_whole(graph, y)

        self.everywhere(build, lambda graph, y: graph.observe(x=2), check)

    def test_a_save(self):
        def build():
            graph, y = self.edited()
            path = tempfile.mkdtemp(dir=self.path)
            graph.save(path)
            graph.set_number(y.operands[1], 7)
            graph.observe(x=2)
            return graph, y, path

        def check(graph, y, path):
            # Whatever is there can be opened, and is one of the two.
            kept = Graph.open(path)
            self.assertIn(kept.values(kept["y"]), ([103], [10], [10, 13]))
            graph.observe(x=3)
            graph.save(path)
            kept = Graph.open(path)
            self.assertEqual(kept.values(kept["y"]), [10, 13, 16])
            shutil.rmtree(path)

        self.everywhere(build, lambda graph, y, path: graph.save(path), check)

    def test_the_first_save(self):
        def build():
            return (*self.edited(), tempfile.mkdtemp(dir=self.path))

        def check(graph, y, path):
            graph.save(path)
            self.assertEqual(Graph.open(path).ticks, 1)
            shutil.rmtree(path)

        self.everywhere(build, lambda graph, y, path: graph.save(path), check)

    def test_working_on_demand(self):
        def build():
            graph, x, y = line()
            graph.observe(x=1)
            graph.observe(x=1)
            return graph, y

        def do(graph, y):
            with graph.on_demand():
                graph.change(0, x=2)

        def check(graph, y):
            graph.settle()
            graph.change(1, x=5)
            # It computes at once again.
            self.assertEqual((graph.work.ran, graph.value(y, 1)), (2, 22))
            self.assertIn(graph.value(y, 0), (10, 13))

        self.everywhere(build, do, check)

    def test_a_budget_holds_or_was_never_set(self):
        def build():
            graph, x, y = line()
            graph.run(y, x=1)
            return graph, y

        def check(graph, y):
            graph.budget(*graph._bounds or ())
            is_bounded = graph._bounds is not None and graph._bounds.operations == 2
            refuses = self.assertRaises(kt.OutOfBudget)
            with refuses if is_bounded else contextlib.nullcontext():
                graph.run(y, x=2)

        self.everywhere(build, lambda graph, y: graph.budget(operations=2), check)

    def test_trying_and_applying_a_replacement(self):
        def build():
            graph, x, y = line()
            graph.run(y, x=1)
            return graph, x, y

        def check(graph, x, y):
            self.assertEqual(graph.run(y), 10)
            self.assertEqual(str(y), "3 * x + 7")
            self.is_whole(graph, y)

        self.everywhere(build, lambda graph, x, y: graph.try_instead(
            y.operands[0], x + x + x, [{x: 2}]), check)

        def tried():
            graph, x, y = build()
            return graph, y, graph.try_instead(y.operands[0], x + x + x, [{x: 2}])

        self.everywhere(tried, lambda graph, y, attempt: attempt.apply(),
                        lambda graph, y, attempt: self.is_whole(graph, y))


class Places(Directory):
    def test_a_relative_path_means_the_directory_of_now(self):
        here, there = self.made("here"), self.made("there")
        os.chdir(here)
        graph, x, y = line()
        graph.run(y, x=1)
        graph.save("lines")
        other = Graph.open("lines")
        other.observe(x=50)
        other.save("lines")
        os.chdir(there)
        graph.observe(x=2)
        graph.observe(x=3)
        graph.save("lines")
        kept = [Graph.open(os.path.join(at, "lines")) for at in (here, there)]
        self.assertEqual([one.values(one["y"]) for one in kept], [[10, 157], [10, 13, 16]])

    def test_a_session_has_one_place_and_one_name(self):
        graph, x, y = line()
        graph.run(y, x=1)
        session = graph.session
        self.assertIsNone(session.last_saved)
        stores = []
        for name in ("here", "there"):
            graph.save(self.at(name), "graph")
            stores.append(kt.Store(self.at(name, "graph")))
        here, there = stores
        self.assertEqual(session.last_saved, here.saved("graph"))
        self.assertIsNone(here.saved("other"))
        graph.observe(x=2)
        for name, store in (("other", here), ("graph", there), ("other", there)):
            with self.assertRaises(kt.Stale):
                session.save(name, store=store)
        self.assertEqual(session.last_saved, here.saved("graph"))
        with session.copy() as copy:
            self.assertEqual((copy.ticks, copy.last_saved), (2, None))
            copy.save("other", store=there)
            self.assertEqual(copy.last_saved, there.saved("other"))
        session.save("graph", store=here)
        self.assertEqual(here.saved("graph")[0], there.saved("graph")[0] + 1)

    def test_a_directory_that_was_moved_keeps_what_it_has(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.save(self.at("now"))
        os.rename(self.at("now"), self.at("backup"))
        graph.observe(x=2)
        graph.save(self.at("now"))
        ticks = [Graph.open(self.at(name)).ticks for name in ("now", "backup")]
        self.assertEqual(ticks, [2, 1])
        shutil.rmtree(self.at("now"))
        graph.save(self.at("now"))
        self.assertEqual(Graph.open(self.at("now")).ticks, 2)
        # Nor is anything lost with the directory that it was saved in first.
        shutil.rmtree(self.at("backup"))
        graph.observe(x=3)
        graph.save(self.at("now"), "again")
        again = Graph.open(self.at("now"), "again")
        self.assertEqual(again.values(again["y"]), [10, 13, 16])
        fork = graph.fork()
        self.assertEqual(fork.values(fork["y"]), [10, 13, 16])

    def test_a_fork_and_an_opened_graph_go_on_like_the_first(self):
        """What a copy took over is as good as what ran: the same changes afterwards
        have the same results, causes, events and logical work."""
        def state(graph):
            session = graph.session
            return [session.result(tick, node.id) for tick in range(graph.ticks)
                    for node in graph.nodes]

        for seed in range(30):
            with self.subTest(seed=seed):
                chance = random.Random(seed)
                graph = Graph()
                x, z = graph.input("x"), graph.input("z")
                nodes = [x, z, graph.parameter("p", 2)]
                for _ in range(8):
                    one, other = chance.choice(nodes), chance.choice(nodes)
                    nodes.append(chance.choice([one + other, one * other, one - 3]))

                def step(graphs, _graph=graph, chance=chance):
                    kind, tick = chance.randrange(5), chance.randrange(max(_graph.ticks, 1))
                    at, value = chance.randrange(len(_graph.nodes)), chance.randint(-3, 3)
                    said = []
                    for one in graphs:
                        node = one.nodes[at]
                        if kind == 0 or not one.ticks:
                            one.observe({"x": value} if value % 2 else {"x": value, "z": tick})
                        elif kind == 1 and node.operation in ("Add", "Multiply", "Subtract"):
                            one.swap(node)
                            one.commit()
                        elif kind == 2:
                            one.restore(tick, node)
                        else:
                            one.change(tick, {node: value})
                        said.append((one.session.spent().logical, one.session.commit))
                    for its in said[1:]:
                        self.assertEqual(its, said[0])

                for _ in range(10):
                    step([graph])
                path = self.made(f"saved{seed}")
                graph.save(path)
                step([graph])
                graph.save(path, "copy")
                graphs = [graph, graph.fork(), Graph.open(path, "copy")]
                graphs.append(graphs[1].fork())
                self.assertEqual(graphs[2].work.ran, 0)
                for _ in range(12):
                    for one in graphs[1:]:
                        one.settle()
                        self.assertEqual(state(one), state(graph))
                    step(graphs)

    def test_what_was_opened_stays_in_its_directory(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.save(self.at("one"))
        # Another graph. The same one would have the same commits.
        other, x, y = line()
        y * 2
        other.observe(x=1)
        other.save(self.at("other"))
        before = os.listdir(self.at("other")), Graph.histories(self.at("other"))
        opened = Graph.open(self.at("one"))
        opened.observe(x=2)
        for this in (opened, opened.fork()):
            for place in ("two", "other"):
                with self.assertRaisesRegex(kt.OpenedElsewhere, "copy"):
                    this.save(self.at(place), "new")
        self.assertFalse(os.path.exists(self.at("two")))
        self.assertEqual((os.listdir(self.at("other")), Graph.histories(self.at("other"))),
                         before)
        opened.save(self.at("one"), "new")
        opened.fork().save(self.at("one"), "newer")
        # What the message says to do instead.
        shutil.copytree(self.at("one"), self.at("two"))
        opened.observe(x=3)
        with self.assertRaises(FileExistsError):
            opened.save(self.at("two"))
        opened.save(self.at("two"), "third")
        self.assertEqual(Graph.open(self.at("two"), "third").ticks, 3)

    def test_the_graph_is_kept_before_its_ticks(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.save(self.path)
        graph.swap(y)
        graph.observe(x=2)
        with mock.patch.object(graph, "_publish", side_effect=OSError):
            with self.assertRaises(OSError):
                graph.save(self.path)
        kept = Graph.open(self.path)
        self.assertEqual((kept.values(kept["y"]), str(kept["y"])), ([10], "3 * x + 7"))

    def test_ticks_that_were_not_kept_follow_the_graph_that_was(self):
        graph, x, y = line()
        graph.run(y, x=1)
        graph.save(self.path)
        graph.set_number(y.operands[1], 100)
        graph.observe(x=2)
        with mock.patch.object(kt.Session, "save", side_effect=OSError):
            with self.assertRaises(OSError):
                graph.save(self.path)
        kept = Graph.open(self.path)
        self.assertEqual((kept.values(kept["y"]), str(kept["y"])), ([103], "3 * x + 100"))
        kept.observe(x=3)
        self.assertEqual(kept.values(kept["y"]), [103, 109])


class Sharing(Directory):
    def test_copies_are_refused_and_fork_is_named(self):
        graph, x, y = line()
        graph.run(y, x=1)
        attempt = graph.try_instead(y.operands[0], x + x + x, [{x: 1}])
        for one in (graph, x, attempt):
            for do in (copy.copy, copy.deepcopy, pickle.dumps):
                with self.assertRaisesRegex(TypeError, "fork"):
                    do(one)

    def test_an_edit_during_a_run_of_another_thread_is_kept(self):
        graph = Graph()
        x = graph.input("x")
        y = x
        for _ in range(3000):
            y = y + 1
        thread = threading.Thread(target=graph.run, args=(y,), kwargs={"x": 1}, daemon=True)
        thread.start()
        added = []
        while thread.is_alive():
            added.append(x * len(added))
        thread.join()
        self.assertGreater(len(added), 0)
        graph.save(self.path)
        kept = Graph.open(self.path)
        self.assertEqual((len(kept), len(kept.nodes)), (len(graph), len(graph.nodes)))
        self.assertEqual([graph.value(node) for node in added], list(range(len(added))))

    def test_edits_and_commits_of_several_threads(self):
        graph, x, y = line()
        graph.run(y, x=1)
        failed, added = [], []

        def work(first):
            try:
                for at in range(40):
                    added.append((x + (first + at), first + at + 1))
                    graph.commit()
            except Exception as error:
                failed.append(error)

        threads = [threading.Thread(target=work, args=(100 * at,)) for at in range(4)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        self.assertEqual(failed, [])
        self.assertEqual([graph.value(node) for node, _ in added], [value for _, value in added])


class Giving(unittest.TestCase):
    def test_a_probe_of_the_next_tick_takes_computed_values_too(self):
        graph, x, y = line()
        z = y * 2
        self.assertEqual(graph.probe(z, {y: 5, x: 1}).value, 10)
        self.assertEqual(graph.probe(z, {y: 5}).value, 10)
        graph.run(z, x=1)
        held = graph.probe(z, {y: 5}, tick=0)
        coming = graph.probe(z, {y: 5}, tick=1)
        self.assertEqual((held.value, coming.value, graph.ticks), (10, 10, 1))
        self.assertEqual([(one.tick, one.node, one.after) for one in coming.changes
                          if one.node is y], [(1, y, 5)])

    def test_a_session_says_what_was_put_in_place_and_what_waits(self):
        graph, x, y = line()
        z = graph.input("z")
        both = y + z
        graph.observe({x: 1, z: 1})
        graph.observe({x: 2, z: 1})
        graph.change(1, {y: 5})
        graph.change(0, {both: 5, z: 7})
        session, all = graph.session, [node.id for node in graph.nodes]
        self.assertEqual(session.replaced(all), [(0, z.id), (0, both.id), (1, y.id)])
        self.assertEqual(session.replaced([y.id]), [(1, y.id)])
        self.assertEqual(session.replaced([]), [])
        self.assertEqual(session.replaced([1000]), [])
        steps = [("observe", [])]
        for asked in (False, True):
            waits = {one.node: one.blockers for one in session.probe(steps, blockers=asked).effects}
            self.assertEqual(waits[both.id], [(2, x.id), (2, z.id)] if asked else None)
        graph.restore(1, y)
        self.assertEqual(session.replaced([y.id]), [])

    def test_a_probe_reads_at_its_tick(self):
        graph, x, y = line()
        for value in (1, 2, 3):
            graph.observe(x=value)
        probed = graph.session.probe([("replace", (0, x.id, 5.0))], 0, [y.id])
        self.assertEqual(probed.results[0].value, 22)
        self.assertEqual(graph.session.probe([], 1, [y.id]).results[0].value, 13)
        self.assertEqual(graph.session.probe([], None, [y.id]).results[0].value, 16)

    def test_values_have_to_be_values(self):
        graph, x, y = line()
        graph.run(y, x=1)
        for wrong in (0, 0.0, False, "", "x", 5, [1], [(x,)], [(x, 1, 2)]):
            with self.assertRaisesRegex(TypeError, "values"):
                graph.run(y, wrong)
        with self.assertRaisesRegex(ValueError, "twice"):
            graph.run(y, [(x, 1), (x, 2)])
        self.assertEqual(graph.run(y, [(x, 2)]), 13)
        self.assertEqual((graph.run(y, {}), graph.run(y, []), graph.run(y, None)), (13,) * 3)

    def test_an_input_called_tick(self):
        graph = Graph()
        tick = graph.input("tick")
        y = tick + 1
        graph.run(y, tick=1)
        graph.observe(tick=5)
        with self.assertRaisesRegex(ValueError, "tick"):
            graph.probe(y, tick=0)
        self.assertEqual(graph.probe(y, {tick: 0}).value, 1)
        self.assertEqual(graph.probe(y, {tick: 0}, tick=0).value, 1)

    def test_an_empty_graph_is_true(self):
        self.assertTrue(Graph())

    def test_ticks_are_integers_of_any_kind(self):
        class Whole:
            def __index__(self):
                return 0

        graph, x, y = line()
        graph.observe(x=1)
        graph.observe(x=2)
        self.assertEqual((graph.value(y, Whole()), graph.result(y, Whole()).value), (10, 10))
        graph.change(Whole(), x=3)
        self.assertEqual(graph.probe(y, x=4, tick=Whole()).value, 19)
        graph.restore(Whole(), x)
        self.assertEqual(graph.values(y), [10, 13])
        for wrong, error in [(0.0, TypeError), (True, TypeError), ("0", TypeError),
                             (-1, ValueError), (1 << 64, ValueError)]:
            for do in (lambda: graph.value(y, wrong), lambda: graph.change(wrong, x=1),
                       lambda: graph.restore(wrong, x), lambda: graph.result(y, wrong),
                       lambda: graph.waits_for(y, wrong), lambda: graph.probe(y, x=1, tick=wrong)):
                with self.assertRaisesRegex(error, "a tick is"):
                    do()
        graph.budget(operations=Whole())
        with self.assertRaises(kt.OutOfBudget):
            graph.run(y, x=1)


class Amounts(unittest.TestCase):
    def test_a_budget_that_makes_no_sense_is_refused_at_once(self):
        for is_started in (False, True):
            graph, x, y = line()
            graph.budget(operations=5)
            if is_started:
                graph.run(y, x=1)
            for wrong, error in [(2.0, TypeError), (True, TypeError), ("2", TypeError),
                                 (-1, ValueError), (1 << 64, ValueError)]:
                for kind in ("operations", "reads", "bytes"):
                    with self.assertRaisesRegex(error, kind):
                        graph.budget(**{kind: wrong})
            # The last one that made sense still holds.
            graph.run(y, x=1)
            graph.budget(operations=2)
            with self.assertRaises(kt.OutOfBudget):
                graph.run(y, x=2)
        for name in ("limit", "remembered"):
            with self.assertRaisesRegex(ValueError, name):
                Graph(**{name: -1})

    def spent(self, graph):
        return graph.session.spent().logical

    def test_each_bound_is_exact(self):
        """Before the first run, afterwards, in a fork and after opening."""
        graph, x, y = line()
        graph.run(y, x=1)
        first = self.spent(graph)
        self.assertEqual((first.operations, first.reads), (5, 4))
        self.assertGreater(first.bytes, 0)
        graph.run(y, x=2)
        later = self.spent(graph)
        self.assertEqual((later.operations, later.reads, graph.work.reads), (3, 4, 4))
        with tempfile.TemporaryDirectory() as path:
            graph.save(path)
            for kind in first._fields:
                enough, short = ({kind: getattr(first, kind) - less} for less in (0, 1))
                fresh, _, its = line()
                fresh.budget(**short)
                with self.assertRaises(kt.OutOfBudget):
                    fresh.run(its, x=1)
                self.assertEqual(fresh.ticks, 0)
                fresh.budget(**enough)
                self.assertEqual(fresh.run(its, x=1), 10)

                enough, short = ({kind: getattr(later, kind) - less} for less in (0, 1))
                opened = Graph.open(path)
                opened.budget(**short)
                graph.budget(**short)
                for bounded in (graph, graph.fork(), opened):
                    with self.assertRaises(kt.OutOfBudget):
                        bounded.run(bounded["y"], x=3)
                    bounded.budget()
                    bounded.settle()
                    self.assertEqual(bounded.value(bounded["y"]), 13)
                    bounded.budget(**enough)
                    self.assertEqual(bounded.run(bounded["y"], x=3), 16)
                graph.budget()
                graph.run(y, x=2)
            with self.assertRaises(kt.TooManyOperations):
                small = Graph.open(path, limit=2)
                small.run(small["y"], x=9)

    def test_results_put_in_doubt_are_counted_once(self):
        graph, x, y = line()
        w = graph.input("w")
        total = y + w
        graph.run(total, x=1, w=1)
        # x, 3 * x, y and total, and with w one more.
        graph.run(total, x=2, w=2)
        self.assertEqual(graph.work.invalidated, 5)
        self.assertEqual(graph.probe(total, x=3, w=3).work.invalidated, 5)
        self.assertEqual(graph.probe(total, x=3).work.invalidated, 4)
        with graph.on_demand():
            graph.change(0, x=3)
            self.assertEqual(graph.work.invalidated, 4)
            graph.settle()
            graph.change(0, x=4, w=4)
            self.assertEqual(graph.work.invalidated, 5)

    def test_old_results_are_remembered_within_bounds(self):
        for remembered, ran in ((1 << 24, 0), (0, 2)):
            graph, x, y = line(remembered=remembered)
            for value in (1, 2, 1):
                graph.run(y, x=value)
            self.assertEqual((graph.work.ran, graph.work.examined), (ran, 3))


class Together(unittest.TestCase):
    """Several values are one change, whatever was so before."""

    def setUp(self):
        self.graph, self.x, y = line()
        self.w = self.graph.input("w")
        self.ratio = y / self.w
        self.graph.observe(x=1, w=1)
        self.places = [(0, node.id) for node in (self.x, self.w, self.ratio)]

    def held(self):
        """What is known without computing anything."""
        found = self.graph.session.results(0, [id for _, id in self.places])
        return [one and one.value for one in found]

    def test_what_was_replaced_before_is_there_again_after_a_refusal(self):
        self.graph.change(0, x=5)
        self.assertEqual(self.held(), [5, 1, 22])
        with self.assertRaises(kt.OperationRefused):
            self.graph.change(0, x=6, w=0)
        self.assertEqual(self.held(), [5, 1, 22])
        self.graph.budget(operations=2)
        with self.assertRaises(kt.OutOfBudget):
            self.graph.change(0, x=6, w=2)
        # Taking it back is not bounded, so nothing is left in doubt.
        self.assertEqual(self.held(), [5, 1, 22])
        self.graph.budget()
        self.graph.restore(0, self.x)
        self.assertEqual(self.held(), [1, 1, 10])

    def test_what_is_in_doubt_is_computed_before(self):
        session = self.graph.session
        session.configure(on_demand=True)
        session.intervene(0, self.x.id, 5.0)
        session.configure(on_demand=False)
        self.assertEqual(self.held()[2], None)
        with self.assertRaises(kt.OperationRefused):
            session.replace([(0, self.x.id, 6.0), (0, self.w.id, 0.0)])
        self.assertEqual(self.held(), [5, 1, 22])
        # A refused change says what it took, and not what taking it back did.
        self.assertEqual(session.spent().invalidated, 5)

    def test_minus_zero_is_another_number(self):
        graph = Graph()
        x = graph.input("x")
        zero = graph.number(0.0)
        y = x * zero
        self.assertEqual(str(graph.run(y, x=1)), "0.0")
        graph.set_number(zero, -0.0)
        self.assertTrue(graph.is_edited)
        self.assertEqual(str(graph.run(y)), "-0.0")


if __name__ == "__main__":
    unittest.main()
