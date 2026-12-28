"""What the boundary promises: typed refusals, ownership, threads and exceptions."""

import ctypes
import gc
import os
import random
import subprocess
import sys
import tempfile
import threading
import unittest
import weakref

import knotrail as kt

try:
    import resource
except ImportError:  # Windows
    resource = None

VERSION = kt.pin(b"tests")
SAVED = os.path.join(
    os.path.dirname(os.path.abspath(__file__)), *[".."] * 3, "tests", "data", "saved-0.7.7.db")


def store_with(*edits):
    store = kt.Store()
    return store, store.commit(edits)


def node(number, label="Op", **properties):
    return kt.PutNode(number, kt.Declaration(label, properties))


def pair():
    """2 reads 1."""
    return store_with(node(1), node(2), kt.SetRow(2, [kt.Use(3, 1)]))


def joined(call):
    if call.observed is not None:
        return call.observed
    return b"".join(given.value or b"-" for given in call.inputs) + b"."


def operations(run=joined, **others):
    return kt.Operations(VERSION, run, **others)


def fails(error):
    def function(_):
        raise error
    return function


class Boundary(unittest.TestCase):
    def test_an_operation_sees_its_declaration_inputs_and_observation(self):
        seen = {}

        def run(call):
            seen[call.node.id] = call
            return b"\0\xff"

        store, commit = store_with(
            node(1), node(2, "Reader", yes=True, half=0.5, most=kt.Uint(2 ** 64 - 1)),
            kt.SetRow(2, [kt.Use(9, 1, "OLD", 0.1, 4, {"why": "é"}, 7), kt.Use(8, 1, "NOW", -0.0),
                          kt.Use(7, 1, "NOW")]))
        roles = {"OLD": kt.Role(delay=1), "NOW": kt.Role(value_only=True)}
        session = kt.Session(store, commit, operations(run, roles=roles))
        events = session.observe({2: b"seen"})
        self.assertEqual([event[:3] for event in events], [(0, 1, "ran"), (0, 2, "ran")])
        self.assertEqual(events[1].cause, session.result(0, 2).cause)
        call = seen[2]
        self.assertEqual((call.node.label, call.observed), ("Reader", b"seen"))
        self.assertEqual(call.node.properties, {"yes": True, "half": 0.5, "most": 2 ** 64 - 1})
        self.assertEqual([given.use for given in call.inputs], store.row(commit, 2))
        self.assertEqual([given.use.id for given in call.inputs], [9, 8, 7])
        self.assertEqual([given.read for given in call.inputs], ["before_start", "value", "value"])
        self.assertEqual(call.inputs[1].value, b"\0\xff")
        self.assertIsNone(call.inputs[1].history)
        self.assertIsNone(seen[1].observed)
        session.observe()
        self.assertEqual(seen[2].inputs[0].history, session.result(0, 1).provenance)

    def test_every_refusal_has_a_type(self):
        store, commit = pair()
        session = kt.Session(store, commit, operations())
        session.observe()
        loop = [kt.PutNode(1, kt.Declaration("Op")), kt.SetRow(1, [kt.Use(4, 2)])]
        ours = store.commit([node(1, "Ours")], [commit])
        theirs = store.commit([node(1, "Theirs")], [commit])
        with tempfile.TemporaryDirectory() as directory:
            broken = os.path.join(directory, "broken")
            with open(broken, "wb") as file:
                file.write(b"no database" * 1000)
            nowhere = os.path.join(directory, "nowhere", "file")
            absent = os.path.join(directory, "absent")
            kept, saved = (os.path.join(directory, name) for name in ("kept", "saved"))
            kt.Store.create(kept).close()
            with open(SAVED, "rb") as file:
                earlier = file.read()
            with open(saved, "wb") as file:
                file.write(earlier)
            other = operations()
            reopened = kt.Store(kept)
            for expected, run in [
                    (kt.Missing, lambda: store.row(commit, 7)),
                    (kt.Missing, lambda: store.graph(kt.pin(b"absent"))),
                    (kt.Absent, lambda: session.observe({7: b""})),
                    (kt.NoFile, lambda: kt.Store(absent)),
                    (kt.FileExists, lambda: kt.Store.create(kept)),
                    (kt.Unsupported, lambda: kt.Store(saved)),
                    (kt.Missing, lambda: kt.Session.resume(reopened, "name", other)),
                    (kt.BadRequest, lambda: kt.Session.resume(store, "name", other)),
                    (kt.BadRequest, lambda: session.save("name")),
                    (kt.Invalid, lambda: store.commit([node(1, "not a name")])),
                    (kt.Invalid, lambda: store.commit(
                        [node(1), kt.SetRow(1, [kt.Use(1, 1, "A", float("nan"))])])),
                    (kt.LimitExceeded, lambda: store.commit([node(1, a=bytes(70_000))])),
                    (kt.Conflict, lambda: store.merge(ours, theirs)),
                    (kt.Cycle, lambda: session.revise(store.commit(loop, [commit]))),
                    (kt.TooManyOperations,
                     lambda: kt.Session(store, commit, other, limit=1).observe()),
                    (kt.DatabaseFailed, lambda: kt.Store(broken)),
                    (kt.DatabaseFailed, lambda: kt.Store.create(nowhere)),
                    (kt.BadRequest, lambda: store.row(commit, -1)),
                    (kt.BadRequest, lambda: store.commit([node(2 ** 64)])),
                    (kt.BadRequest, lambda: store.commit([], branch="main")),
                    (kt.BadRequest, lambda: kt._library.call("nothing"))]:
                with self.subTest(expected.__name__):
                    with self.assertRaises(expected) as caught:
                        run()
                    self.assertIs(type(caught.exception), expected)
            reopened.close()
            self.assertFalse(os.path.exists(absent))
            with open(saved, "rb") as file:
                self.assertEqual(file.read(), earlier)
        with self.assertRaises(kt.Conflict) as caught:
            store.merge(ours, theirs)
        self.assertEqual(caught.exception.places, [("node", 1)])
        # None of that changed anything.
        self.assertEqual((session.commit, session.ticks), (commit, 1))
        self.assertEqual(session.result(0, 2).value, b"..")

    def test_a_refusal_names_the_place(self):
        store, commit = pair()
        session = kt.Session(store, commit, operations())
        session.observe({1: b"given"})
        smaller = store.commit([kt.SetRow(2, []), kt.RemoveNode(1)], [commit])
        candidate = store.commit([kt.SetRow(2, [kt.Use(3, 1, "MAY")])], [commit])

        def fresh(**changed):
            return kt.Session(store, candidate, operations(
                roles={"MAY": kt.Role(candidate=True)}, **changed)).observe()

        for expected, place, run in [
                (kt.Absent, ("tick", None, 5), lambda: session.intervene(5, 1, b"")),
                (kt.Absent, ("occurrence", 7, 0), lambda: session.restore(0, 7)),
                (kt.Absent, ("occurrence", 7, 1), lambda: session.observe({7: b""})),
                (kt.Stranded, (None, 1, None), lambda: session.revise(smaller)),
                (kt.Foreign, (None, 2, 0), lambda: fresh(select=lambda call: [9])),
                (kt.Foreign, (None, 1, 0), lambda: fresh(waits=lambda call: [9]))]:
            with self.subTest(place):
                with self.assertRaises(expected) as caught:
                    run()
                found = caught.exception
                self.assertEqual((getattr(found, "what", None), found.node,
                                  getattr(found, "tick", None)), place)
        self.assertEqual((session.commit, session.ticks), (commit, 1))

    def test_a_stop_without_a_change_does_nothing(self):
        store, commit = pair()
        session = kt.Session(store, commit, operations())
        session.stop()
        self.assertEqual(len(session.observe()), 2)

    def test_a_stale_writer_is_refused_and_both_branches_stay(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "graphs")
            with kt.Store.create(path) as one, kt.Store(path) as two:
                first = one.commit([node(1)], branch="main")
                with self.assertRaises(kt.Stale):
                    two.commit([node(2)], branch="main")
                self.assertEqual(one.start_branch("trial", "main"), first)
                second = one.commit([node(2)], [first], "trial")
                self.assertEqual(two.heads(), {"main": first, "trial": second})
            with kt.Store(path) as again:
                self.assertEqual([found.id for found in again.nodes(second)], [1, 2])

    def test_what_an_operation_raises_is_the_cause_and_nothing_changes(self):
        store, commit = pair()
        asked = []

        def run(call):
            asked.append(call.node.id)
            if call.observed == b"bad":
                raise KeyError("why")
            return joined(call)

        session = kt.Session(store, commit, operations(run))
        session.observe({1: b"good"})
        before = session.results(0, [1, 2])
        asked.clear()
        with self.assertRaises(kt.OperationRefused) as caught:
            session.observe({1: b"bad"})
        refusal = caught.exception
        self.assertEqual((refusal.node, refusal.tick, refusal.reason), (1, 1, "KeyError"))
        self.assertIsInstance(refusal.__cause__, KeyError)
        self.assertEqual(asked, [1])
        self.assertEqual((session.ticks, session.results(0, [1, 2])), (1, before))
        session.observe({1: b"good"})
        self.assertEqual(session.result(1, 2).value, b"good.")

    def test_selecting_waiting_and_wrong_replies_refuse_too(self):
        store, commit = store_with(node(1), node(2), kt.SetRow(2, [kt.Use(3, 1, "MAY")]))
        roles = {"MAY": kt.Role(candidate=True)}
        error = LookupError("why")
        for changed, cause in [
                ({"select": fails(error)}, LookupError), ({"waits": fails(error)}, LookupError),
                ({"select": lambda call: ["3"]}, None), ({"waits": lambda call: ["rain"]}, None),
                ({"waits": lambda call: 1}, TypeError), ({"run": lambda call: "text"}, TypeError),
                ({"encode": lambda value: "text"}, TypeError)]:
            with self.subTest(changed):
                session = kt.Session(store, commit, operations(**{"roles": roles, **changed}))
                with self.assertRaises(kt.OperationRefused) as caught:
                    session.observe()
                self.assertEqual(caught.exception.tick, 0)
                self.assertEqual(type(caught.exception.__cause__), cause or type(None))
                self.assertEqual(session.ticks, 0)

    def test_a_change_is_refused_and_undone_exactly_if_waits_raised(self):
        # 3 reads 2 and 1, 4 reads what 1 gave a tick before.
        edits = [
            node(1), node(2), node(3), node(4), kt.SetRow(2, [kt.Use(1, 1)]),
            kt.SetRow(3, [kt.Use(2, 2), kt.Use(3, 1)]), kt.SetRow(4, [kt.Use(4, 1, "OLD")])]
        dice = random.Random(7)
        failing, raised, reused = set(), [], 0

        def waits(call):
            if call.node.id in failing:
                raised.append(call.node.id)
                raise LookupError
            return []

        def held():
            return [session.commit, *(session.results(tick, range(1, 5))
                                      for tick in range(session.ticks))]

        with (tempfile.TemporaryDirectory() as directory,
              kt.Store.create(os.path.join(directory, "graphs")) as store):
            commit = store.commit(edits, branch="main")
            other = store.commit(
                [kt.SetRow(3, [kt.Use(3, 1), kt.Use(2, 2)])], [commit], branch="main")
            chosen = operations(waits=waits, roles={"OLD": kt.Role(delay=1)})
            session = kt.Session(store, commit, chosen)
            session.observe()
            refusals = 0
            for number in range(1000):
                if number % 50 == 49:
                    # Results come from the file from now on.
                    session.save("one")
                    session = kt.Session.resume(store, "one", chosen)
                    session.settle()
                before = held()
                failing.update(dice.sample(range(1, 5), dice.randrange(3)))
                raised.clear()
                tick, value = dice.randrange(session.ticks), dice.choice([b"a", b"%d" % number])
                change = dice.choice([
                    lambda: session.intervene(tick, dice.randrange(1, 5), value),
                    lambda: session.restore(tick, dice.randrange(1, 5)),
                    lambda: session.revise(dice.choice([commit, other])),
                    lambda: session.observe({1: value}) if session.ticks < 6 else []])
                try:
                    events = change()
                    self.assertEqual(raised, [])
                    reused += any(event.outcome in ("remembered", "recalled") for event in events)
                except kt.OperationRefused as refusal:
                    refusals += 1
                    self.assertEqual([refusal.node], raised)
                    self.assertEqual(held(), before)
                failing.clear()
        self.assertGreater(refusals, 20)
        self.assertGreater(reused, 20)

    def test_a_remembered_result_is_used_without_asking_what_it_waits_for(self):
        store, commit = pair()
        fail = []

        def waits(call):
            if fail:
                raise LookupError
            return []

        session = kt.Session(store, commit, operations(waits=waits))
        session.observe({1: b"a"})
        session.intervene(0, 1, b"b")
        fail.append(True)
        events = session.restore(0, 1)
        self.assertEqual([event.outcome for event in events], ["remembered", "remembered"])
        before = session.results(0, [1, 2])
        with self.assertRaises(kt.OperationRefused):
            session.observe({1: b"c"})
        self.assertEqual((session.ticks, session.results(0, [1, 2])), (1, before))

    def test_an_interrupt_comes_through_as_itself(self):
        store, commit = pair()
        for asked in ("run", "waits"):
            session = kt.Session(store, commit, operations(**{asked: fails(KeyboardInterrupt())}))
            with self.assertRaises(KeyboardInterrupt):
                session.observe()
            self.assertEqual(session.ticks, 0)

    def test_a_call_from_an_operation_or_another_thread_is_refused_and_not_stuck(self):
        store, commit = pair()
        inside, leave, found = threading.Event(), threading.Event(), []

        def run(call):
            if call.node.id == 1:
                for busy in (session.observe, lambda: store.commit([])):
                    try:
                        busy()
                    except kt.Refused as refusal:
                        found.append(type(refusal))
                # Other sessions are free, and so is reading.
                other = kt.Session(store, commit, operations())
                other.observe()
                found.append(other.result(0, 2).value)
                found.append(len(store.nodes(commit)))
                inside.set()
                leave.wait(10)
            return joined(call)

        session = kt.Session(store, commit, operations(run))
        thread = threading.Thread(target=session.observe)
        thread.start()
        self.assertTrue(inside.wait(10))
        with self.assertRaises(kt.Busy):
            session.result(0, 1)
        number = session.number
        leave.set()
        thread.join()
        self.assertEqual(found, [kt.Busy, kt.Busy, b"..", 2])
        self.assertEqual(session.result(0, 2).value, b"..")
        session.close()
        session.close()
        with self.assertRaises(kt.Closed):
            session.observe()
        with self.assertRaises(kt.Closed):
            kt._library.call("close", handle=number)

    def test_another_thread_can_stop_a_change(self):
        store, commit = pair()
        inside = threading.Event()

        def run(call):
            inside.set()
            while not call.is_stopped():
                pass
            return b"not used"

        session = kt.Session(store, commit, operations(run))
        stopper = threading.Thread(target=lambda: (inside.wait(10), session.stop()))
        stopper.start()
        with self.assertRaises(kt.Stopped):
            session.observe()
        stopper.join()
        self.assertEqual(session.ticks, 0)

    def test_closing_in_an_operation_lets_the_call_end(self):
        store, commit = pair()

        def run(call):
            session.close()
            store.close()
            return joined(call)

        session = kt.Session(store, commit, operations(run))
        self.assertEqual([event.outcome for event in session.observe()], ["ran", "ran"])
        with self.assertRaises(kt.Closed):
            session.result(0, 1)

    def test_the_program_in_the_guide_runs(self):
        root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../..")
        with open(os.path.join(root, "docs/bindings.md"), encoding="utf-8") as guide:
            program = guide.read().split("```python\n")[1].split("```")[0]
        paths = os.pathsep.join(os.path.abspath(path) for path in sys.path if path)
        with tempfile.TemporaryDirectory() as directory:
            shown = subprocess.run(
                [sys.executable, "-c", program], check=True, text=True, cwd=directory,
                stdout=subprocess.PIPE, env=dict(os.environ, PYTHONPATH=paths))
        self.assertEqual(shown.stdout, "15.0\n")

    def test_a_reply_to_the_library_lives_as_long_as_its_host(self):
        library = kt._library
        host, reply = library.Host(lambda request: {"value": request["ask"]}), library.Bytes()
        request = b'{"ask": "same"}'
        host(0, ctypes.cast(ctypes.c_char_p(request), ctypes.c_void_p).value, len(request),
             ctypes.pointer(reply))
        kept = ctypes.cast(ctypes.c_char_p(host.reply), ctypes.c_void_p).value
        self.assertEqual((reply.data, reply.length), (kept, len(host.reply)))
        self.assertEqual(host.reply, b'{"value": "same"}')

    @unittest.skipIf(resource is None, "needs the peak of resident memory")
    def test_replies_are_freed(self):
        store, commit = store_with(node(1))
        session = kt.Session(store, commit, operations(lambda call: bytes(100_000)))
        session.observe()

        def peak():
            unit = 1 if sys.platform == "darwin" else 1024
            return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * unit

        session.result(0, 1)
        before = peak()
        for _ in range(300):  # 60 MB of replies
            session.result(0, 1)
        self.assertLess(peak() - before, 20 << 20)

    def test_nothing_stays_open_once_forgotten(self):
        store, commit = pair()
        session = kt.Session(store, commit, operations())
        session.observe()
        number, gone = session.number, weakref.ref(session)
        gc.disable()
        try:
            del session
            self.assertIsNone(gone())
        finally:
            gc.enable()
        with self.assertRaises(kt.Closed):
            kt._library.call("close", handle=number)

    def test_a_saved_session_goes_on_in_another_process(self):
        with tempfile.TemporaryDirectory() as directory:
            graphs = os.path.join(directory, "graphs")
            with kt.Store.create(graphs) as store:
                commit = store.commit([node(1), node(2), kt.SetRow(2, [kt.Use(3, 1)])],
                                      branch="main")
                with kt.Session(store, commit, operations()) as session:
                    session.observe({1: b"kept"})
                    session.intervene(0, 2, b"replaced")
                    session.save("one")
                    session.observe({1: b"later"})
                    session.save("one")
                    expected = [session.results(tick, [1, 2]) for tick in range(2)]
            program = (
                "import sys, test_boundary as t\n"
                "kt = t.kt\n"
                "store = kt.Store(sys.argv[1])\n"
                "session = kt.Session.resume(store, 'one', t.operations())\n"
                "assert session.settle() == []\n"
                "print([session.results(tick, [1, 2]) for tick in range(session.ticks)])\n")
            again = subprocess.run(
                [sys.executable, "-c", program, graphs], check=True, text=True,
                stdout=subprocess.PIPE, cwd=os.path.dirname(os.path.abspath(__file__)))
            self.assertEqual(again.stdout.strip(), str(expected))

    def test_a_save_is_refused_until_its_commit_is_published(self):
        with (tempfile.TemporaryDirectory() as directory,
              kt.Store.create(os.path.join(directory, "graphs")) as store):
            store.commit([node(1)], branch="main")
            loose = store.commit([node(1), node(2)])
            session = kt.Session(store, loose, operations())
            session.observe({1: b"kept"})
            with self.assertRaises(kt.Unpublished) as caught:
                session.save("one")
            self.assertEqual(caught.exception.commit, loose)
            with self.assertRaises(kt.Missing):
                kt.Session.resume(store, "one", operations())
            store.commit([node(1), node(2)], branch="aside")
            session.save("one")
            again = kt.Session.resume(store, "one", operations())
            self.assertEqual(again.result(0, 1), session.result(0, 1))
            # Whoever saved last goes on, and the other one is told.
            again.observe()
            again.save("one")
            session.observe()
            with self.assertRaises(kt.Stale):
                session.save("one")
            changed = kt.Operations(kt.pin(b"changed"), joined)
            with self.assertRaises(kt.OtherContract):
                kt.Session.resume(store, "one", changed)


if __name__ == "__main__":
    unittest.main()
