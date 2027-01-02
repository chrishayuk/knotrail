"""Requests as another language would write them, and what holds both sides together."""

import ctypes
import glob
import json
import os
import re
import subprocess
import sys
import threading
import unittest
from unittest import mock

import knotrail as kt

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "../../..")
LIBRARY = kt._library
ZERO = "00" * 32
DECLARED = {"label": "Op", "origin": 1, "properties": []}
USE = {"id": 1, "target": 1, "port": 0, "weight": "00" * 8, **DECLARED}
OPERATIONS = {"version": ZERO}
LIMITS = {"operations": 100, "remembered": 0}


def content(name):
    with open(os.path.join(ROOT, name), encoding="utf-8") as file:
        return file.read()


def ask(request, answer=None):
    callback = LIBRARY.NOBODY if answer is None else LIBRARY.CALLBACK(LIBRARY.Host(answer))
    return LIBRARY.exchange(LIBRARY.LIBRARY, request, callback)


def alone(program, library=None):
    """Run a program that may end its process."""
    paths = os.pathsep.join([HERE, *(os.path.abspath(path) for path in sys.path if path)])
    names = dict(os.environ, PYTHONPATH=paths)
    names.update({LIBRARY.VARIABLE: library} if library else {})
    ran = subprocess.run([sys.executable, "-c", program], env=names, text=True,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return ran.returncode, ran.stdout


class Pretended:
    """A library that gives one reply to everything."""

    def __init__(self, reply):
        self.reply = json.dumps(reply).encode()

    def knotrail_call(self, _request, _length, _callback, _context, reply):
        reply._obj.data = ctypes.cast(ctypes.c_char_p(self.reply), ctypes.c_void_p).value
        reply._obj.length = len(self.reply)

    def knotrail_free(self, reply):
        pass


class Requests(unittest.TestCase):
    def refuses(self, request, named, answer=None, kind=kt.BadRequest):
        with self.subTest(named):
            with self.assertRaises(kind) as caught:
                ask(request, answer)
            self.assertIn(named, str(caught.exception))

    def test_both_sides_refuse_another_format_and_name_both(self):
        mine = LIBRARY.FORMAT
        with mock.patch.object(LIBRARY, "FORMAT", mine + 1):
            with self.assertRaises(kt.WrongFormat) as caught:
                LIBRARY.load()
        self.assertEqual((caught.exception.library, caught.exception.caller), (mine, mine + 1))
        self.assertIn(f"format {mine},", str(caught.exception))
        self.assertIn(f"format {mine + 1}", str(caught.exception))
        self.refuses({"do": "format", "caller": mine + 1}, f"format {mine + 1}",
                     kind=kt.WrongFormat)
        # A library that does not look, and one from before there was a format.
        old = {"refused": {"kind": "request", "message": "there is no request format"}}
        for reply, its in (({"done": mine + 6}, mine + 6), (old, None)):
            with self.assertRaises(kt.WrongFormat) as caught:
                LIBRARY.check_format(Pretended(reply))
            self.assertEqual((caught.exception.library, caught.exception.caller), (its, mine))
            self.assertIn(f"format {mine}", str(caught.exception))
        self.assertEqual(LIBRARY.check_format(Pretended({"done": mine})), None)

    def test_a_field_that_does_not_exist_is_refused_by_name(self):
        store = ask({"do": "open"})
        put = {"edit": "put_node", "id": 1, **DECLARED}
        commit = {"do": "commit", "store": store, "parents": [], "edits": [put]}
        made = ask(commit)
        session = {"do": "session", "store": store, "commit": made, "limits": LIMITS,
                   "operations": OPERATIONS}

        def edited(edit):
            return {**commit, "edits": [edit]}

        def operated(**operations):
            return {**session, "operations": {**OPERATIONS, **operations}}

        for request, named in [
                ({**commit, "brnch": "main"}, "brnch"), ({"do": "open", "pth": "x"}, "pth"),
                (edited({**put, "properteis": []}), "properteis"),
                (edited({"edit": "remove_node", "id": 1, "label": "Op"}), "label"),
                (edited({"edit": "set_row", "owner": 1, "uses": [{**USE, "wieght": 1}]}), "wieght"),
                (edited({"edit": "replace_use", "use": 5}), "use"),
                ({**session, "limit": 5}, "limit"),
                ({**session, "limits": {**LIMITS, "workers": 2}}, "workers"),
                (operated(selcts=True), "selcts"),
                (operated(roles={"MAY": {"candidte": True}}), "candidte"),
                (operated(roles={"MAY": 5}), "role")]:
            self.refuses(request, named)
        opened = ask(session)
        observe = {"do": "observe", "session": opened, "values": []}
        self.refuses({**observe, "values": [{"node": 1, "value": "", "tick": 0}]}, "tick")
        for reply, named in [({"value": "", "eror": "no"}, "eror"), ({"error": 5}, "error"),
                             ({"value": "", "error": 5}, "error"), ([], "object")]:
            self.refuses(observe, named, lambda _, reply=reply: reply, kt.OperationRefused)
        self.assertEqual(ask({"do": "describe_session", "session": opened})["ticks"], 0)

    def test_only_lower_case_hexadecimal_is_read(self):
        store = ask({"do": "open"})
        made = ask({"do": "commit", "store": store, "parents": [],
                    "edits": [{"edit": "put_node", "id": 1, **DECLARED}]})
        self.assertRegex(made, "[a-f]")
        self.refuses({"do": "nodes", "store": store, "commit": made.upper()}, "lower-case")
        session = ask({"do": "session", "store": store, "commit": made, "limits": LIMITS,
                       "operations": OPERATIONS})
        observe = {"do": "observe", "session": session, "values": []}
        self.refuses(observe, "lower-case", lambda _: {"value": "AB"}, kt.OperationRefused)
        self.assertEqual(len(ask(observe, lambda _: {"value": "ab"})), 1)

    def test_no_place_for_a_reply_and_impossible_lengths_end_nothing(self):
        code, shown = alone(
            "import ctypes, json, knotrail._library as l\n"
            "l.LIBRARY.knotrail_free(None)\n"
            "l.LIBRARY.knotrail_call(b'{}', 2, l.NOBODY, 0, None)\n"
            "for length in (-1, 2 ** (8 * ctypes.sizeof(ctypes.c_size_t) - 1)):\n"
            "    reply = l.Bytes()\n"
            "    l.LIBRARY.knotrail_call(b'{}', length, l.NOBODY, 0, ctypes.byref(reply))\n"
            "    print(json.loads(ctypes.string_at(reply.data, reply.length))['refused']['kind'])\n"
            "    l.LIBRARY.knotrail_free(ctypes.byref(reply))\n")
        self.assertEqual((code, shown), (0, "request\nrequest\n"))

    def test_a_reply_of_impossible_length_refuses_the_change(self):
        code, shown = alone(
            "import knotrail as kt, knotrail._library as l\n"
            "class Host(l.Host):\n"
            "    def __call__(self, context, request, length, reply):\n"
            "        super().__call__(context, request, length, reply)\n"
            "        reply[0].length = -1\n"
            "l.Host = Host\n"
            "store = kt.Store()\n"
            "commit = store.commit([kt.PutNode(1, kt.Declaration('Op'))])\n"
            "session = kt.Session(store, commit, kt.Operations(bytes(32), lambda call: b''))\n"
            "try:\n"
            "    session.observe()\n"
            "except kt.OperationRefused as refusal:\n"
            "    print(refusal.node, session.ticks)\n")
        self.assertEqual((code, shown), (0, "1 0\n"))

    def test_a_panic_ends_neither_the_process_nor_other_sessions(self):
        self.refuses({"do": "panic"}, "there is no request")
        # The same library with one more request, which panics.
        code, shown = alone(
            "import threading, knotrail as kt\n"
            "def kind(run):\n"
            "    try:\n"
            "        run()\n"
            "    except kt.Refused as refusal:\n"
            "        return type(refusal).__name__\n"
            "store = kt.Store()\n"
            "commit = store.commit([kt.PutNode(1, kt.Declaration('Op'))])\n"
            "def fresh():\n"
            "    return kt.Session(store, commit, kt.Operations(bytes(32), lambda call: b'x'))\n"
            "one, two = fresh(), fresh()\n"
            "print(kind(lambda: kt._library.call('panic')))\n"
            "inside = lambda: print(kind(lambda: one._call('panic')))\n"
            "thread = threading.Thread(target=inside)\n"
            "thread.start()\n"
            "thread.join()\n"
            "print(kind(one.observe), kind(lambda: one.ticks))\n"
            "store.commit([], [commit])\n"
            "print(len(two.observe()), len(fresh().observe()))\n",
            os.environ["KNOTRAIL_PANICS"])
        self.assertEqual((code, shown), (0, "Panicked\nPanicked\nPanicked Panicked\n1 1\n"))

    def test_both_sides_and_the_guide_name_the_same_requests(self):
        engine = content("bindings/c/src/requests.rs").split("#[cfg(test)]\nmod tests")[0]
        there = set(re.findall(r'^ +"(\w+)" =>', engine, re.M)) - {"panic"}
        package = "".join(content(path) for path in glob.glob(
            os.path.join(ROOT, "bindings/python/knotrail/*.py")))
        here = set(re.findall(r'(?:call[,(]|change\(|"do":)\s*"(\w+)"', package))
        table = content("docs/bindings.md").split("| `do` |")[1].split("\n\n")[0]
        told = {name for row in table.splitlines()[2:]
                for name in re.findall(r"`(\w+)`", row.split("|")[1])}
        self.assertGreater(len(there), 20)
        self.assertEqual((here, told), (there, there))

    def test_both_sides_and_the_guide_name_the_same_refusals(self):
        engine = content("bindings/c/src/refused.rs").split("#[cfg(test)]")[0]
        there = set(re.findall(r'(?:new\(|=> \(?|const OTHER: &str = )"(\w+)"', engine))
        there -= {"tick", "occurrence", "observation", "result"}  # What can be absent.
        table = content("docs/bindings.md").split("| `kind` |")[1].split("\n\n")[0]
        told = {name for row in table.splitlines()[2:]
                for name in re.findall(r"`(\w+)`", row.split("|")[1])}
        self.assertGreater(len(there), 20)
        self.assertEqual((set(kt.errors.KINDS), told), (there, there))
        for kind in kt.errors.KINDS.values():
            self.assertIn(kind.__name__, kt.__all__)
            self.assertIs(getattr(kt, kind.__name__), kind)


class Threads(unittest.TestCase):
    def together(self, *targets):
        failed = []

        def guarded(target):
            try:
                target()
            except BaseException as error:
                failed.append(error)

        threads = [threading.Thread(target=guarded, args=[target], daemon=True)
                   for target in targets]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(60)
        self.assertFalse([thread for thread in threads if thread.is_alive()], "stuck")
        self.assertEqual(failed, [])

    def test_reading_and_committing_take_turns(self):
        store = kt.Store()
        commit = store.commit([kt.PutNode(node, kt.Declaration("Op")) for node in range(1, 201)])

        def read():
            for _ in range(200):
                self.assertEqual(len(store.nodes(commit)), 200)

        def write():
            for _ in range(200):
                store.commit([kt.PutNode(1, kt.Declaration("Other"))], [commit])

        self.together(*[read] * 4, *[write] * 4)

    def test_nothing_gets_stuck_while_sessions_of_the_store_compute(self):
        store = kt.Store()
        commit = store.commit([kt.PutNode(node, kt.Declaration("Op")) for node in range(1, 4)])
        committed = []
        done = threading.Event()

        def run(call):
            # Allowed at any time, also while another thread wants to commit.
            store.row(commit, call.node.id)
            nested = kt.Session(store, commit, kt.Operations(bytes(32), lambda call: b"y"))
            nested.observe()
            # Whether a writer meets a session depends on the machine. This always does.
            with self.assertRaises(kt.Busy):
                store.commit([], [commit])
            return b"x"

        def compute():
            session = kt.Session(store, commit, kt.Operations(bytes(32), run))
            for _ in range(100):
                session.observe()

        def write():
            while not done.is_set() or not committed:
                try:
                    committed.append(store.commit([], [commit]))
                except kt.Busy:
                    pass

        writers = [threading.Thread(target=write, daemon=True) for _ in range(2)]
        for thread in writers:
            thread.start()
        try:
            self.together(compute, compute)
        finally:
            done.set()
        for thread in writers:
            thread.join(60)
            self.assertFalse(thread.is_alive(), "stuck")
        self.assertTrue(committed)


if __name__ == "__main__":
    unittest.main()
