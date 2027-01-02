"""The same as bindings/c/examples/arithmetic.rs, through `Graph`.

python3 arithmetic.py script FILE
python3 arithmetic.py learn DIRECTORY
python3 arithmetic.py carry-on DIRECTORY FROM TO N
"""

import hashlib
import os
import struct
import sys

import knotrail as kt
from knotrail import Graph

EXAMPLES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../examples")
sys.path.insert(0, EXAMPLES)

import histories  # noqa: E402
from learning import Line  # noqa: E402

BUILD = {"Add": lambda a, b: a + b, "Subtract": lambda a, b: a - b,
         "Multiply": lambda a, b: a * b, "Divide": lambda a, b: a / b}


def shown(value):
    if value is None:
        return "-"
    return "7ff8000000000000" if value != value else struct.pack(">d", value).hex()


def number(text):
    return struct.unpack(">d", bytes.fromhex(text))[0]


def refused(error):
    if isinstance(error, kt.OperationRefused):
        return f"operation {error.node} {error.tick} {error.reason}"
    if isinstance(error, kt.Stranded):
        return f"stranded {error.node}"
    if isinstance(error, kt.Absent):
        return f"absent {error.tick}"
    return {kt.Cycle: "cycle", kt.OutOfBudget: "budget"}[type(error)]


class Script:
    """Steps on a graph, by the numbers of its operations."""

    def __init__(self):
        self.graph = Graph()
        self.lazily = None

    def run(self, lines):
        for line in lines:
            try:
                yield f"{line}: {self.step(*line.split(' '))}"
            except kt.Refused as refusal:
                yield f"{line}: refused {refused(refusal)}"

    def step(self, do, *words):
        said = getattr(self, "do_" + do)(*words)
        return "done" if said is None else said

    def node(self, id):
        return self.graph._expression(int(id))

    def given(self, words):
        pairs = [word.split("=") for word in words]
        return {self.node(id): None if bits == "-" else number(bits) for id, bits in pairs}

    def told(self):
        work = self.graph.work
        return f"examined {work.examined} reads {work.reads} doubted {work.invalidated}" + "".join(
            f" {event.tick}:{event.node.id}:{event.outcome}" for event in work.events)

    def do_input(self, name):
        self.graph.input(name)

    def do_parameter(self, name, start):
        self.graph.parameter(name, number(start))

    def do_number(self, value):
        self.graph.number(number(value))

    def do_negate(self, id):
        -self.node(id)

    def do_operation(self, label, left, right):
        BUILD[label](self.node(left), self.node(right))

    def do_swap(self, id):
        self.graph.swap(self.node(id))

    def do_operands(self, id, left, right):
        self.graph.set_operands(self.node(id), self.node(left), self.node(right))

    def do_set(self, id, value):
        self.graph.set_number(self.node(id), number(value))

    def do_remove(self, id):
        self.graph.remove(self.node(id))

    def do_discard(self):
        self.graph.discard()

    def do_limit(self, operations):
        self.graph.budget(operations=None if operations == "-" else int(operations))

    def do_demand(self):
        self.lazily = self.graph.on_demand()
        self.lazily.__enter__()

    def do_settle(self):
        self.lazily.__exit__(None, None, None)
        return self.told()

    def do_commit(self):
        self.graph.commit()
        return self.told()

    def do_observe(self, *values):
        self.graph.observe(self.given(values))
        return self.told()

    def do_change(self, tick, *values):
        given = self.given(values)
        if None in given.values():
            self.graph.restore(int(tick), *given)
        else:
            self.graph.change(int(tick), given)
        return self.told()

    def do_probe(self, tick, id, *values):
        found = self.graph.probe(self.node(id), self.given(values), tick=int(tick))
        changes = [f" {one.tick}:{one.node.id}:{shown(one.before)}:{shown(one.after)}"
                   for one in found.changes]
        work = found.work
        return shown(found.value) + "".join(changes) + (
            f" examined {work.examined} ran {work.ran} doubted {work.invalidated}")

    def do_instead(self, old, new, *case):
        return self.instead(self.graph, int(old), int(new), self.given(case))

    @staticmethod
    def instead(graph, old, new, case):
        """None if the case itself does not show agreement."""
        nodes = [graph._expression(id) for id in (old, new)]
        case = {node.id: value for node, value in case.items()}
        attempt = graph.try_instead(*nodes, [{graph._expression(id): value
                                              for id, value in case.items()}])
        if attempt.verdict != "same":
            return None
        try:
            attempt.apply()
        except kt.CannotReplace as no:
            return f"cannot {no.tick} {no.node.id}"
        return "replaced"

    def do_read(self, tick, id):
        return shown(self.graph.value(self.node(id), int(tick), default=None))

    def do_dump(self):
        session = self.graph.session
        lines = [f"graph {session.commit.hex()}"]
        for tick in range(self.graph.ticks):
            for node in self.graph.nodes:
                held = session.result(tick, node.id)
                lines.append(f"{tick} {node.id} {shown(held.value)} {held.cause[:8].hex()} "
                             f"{held.provenance[:8].hex()}")
        return "\n".join(lines)


def told(line, name, examined, ran):
    graph = line.graph
    columns = [graph.values(node) for node in graph.nodes]
    digest = hashlib.sha256()
    for tick in range(graph.ticks):
        for column in columns:
            digest.update(bytes.fromhex(shown(column[tick])))
    print(f"{name}: {graph.ticks} ticks, every value {digest.hexdigest()}")
    print(f"examined {examined}, ran {ran}")
    for count in [1, 4, 6, 7, 10, 100, 730, 1000, graph.ticks]:
        print(count, *(shown(value) for value in line.after(count)))


def taught(line, ticks, is_wrong=False):
    examined = ran = 0
    for _ in range(ticks):
        histories.teach(line, 1, is_wrong)
        examined, ran = examined + line.graph.work.examined, ran + line.graph.work.ran
    return examined, ran


def learn(path):
    main = Line()
    told(main, "main", *taught(main, histories.TICKS, True))
    main.graph.save(path, "main")
    for tick in (6, 7, histories.TICKS - 1):
        found = main.graph.probe(main.prediction, x=42, tick=tick)
        print(f"x = 42 at {tick}: {shown(found.value)}")
    corrected = Line(main.graph.fork())
    # The other program does this too. Otherwise the early ticks, which nothing
    # reads, would count in the last figure.
    corrected.graph.settle()
    print("replaced", histories.correct(corrected))
    work = corrected.graph.work
    told(corrected, "corrected", work.examined, work.ran)
    corrected.graph.save(path, "corrected")
    clean = Line()
    told(clean, "clean", *taught(clean, histories.TICKS))
    for x in (10, 1000, -20):
        print(f"x = {x}: {shown(clean.experience(x))}")


def carry_on(path, start, name, ticks):
    line = Line(Graph.open(path, start))
    line.graph.settle()
    print(line.graph.work.ran)
    told(line, name, *taught(line, int(ticks)))
    line.graph.save(path, name)


def script(file):
    with open(file, encoding="utf-8") as steps:
        for said in Script().run(steps.read().splitlines()):
            print(said)


if __name__ == "__main__":
    {"script": script, "learn": learn, "carry-on": carry_on}[sys.argv[1]](*sys.argv[2:])
