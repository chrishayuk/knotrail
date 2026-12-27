"""The sequence of the goal 4 acceptance test on a small water supply.

bindings/c/examples/sequence.rs does the same straight on the engine, and both
must print the same bytes.

sequence.py warm DIRECTORY           the first steps, then save
sequence.py resume DIRECTORY         the others, after a restart
sequence.py cold DIRECTORY N COMMIT  step N from nothing, then the others
"""

import os
import struct
import sys

import knotrail as kt

FIRST = 8  # steps before the restart
NODES = range(1, 10)
STOPS = 1e6
NUMBER = struct.Struct("<d")
running = None


def weighted(call):
    total = 0.0
    for given in call.inputs:
        if given.read == "value":
            total += given.value * given.use.weight
    return total


def select(call):
    if weighted(call) < call.node.properties.get("least", 0.0):
        # One is enough, the first in the row.
        return [given.use.id for given in call.inputs if given.use.label == "RESERVE"][:1]
    return []


def waits(call):
    if call.node.label == "Approval" and call.observed is None:
        return [kt.OBSERVATION]
    return []


def run(call):
    numbers, label = call.node.properties, call.node.label
    if label == "Source":
        flow = numbers["usual"] if call.observed is None else call.observed
        if flow == STOPS:
            running.stop()
            return 0.0
        if flow < 0:
            raise ValueError(f"{flow} cannot flow")
        return flow
    total = weighted(call)
    if label == "Capped":
        return numbers["most"] if total > numbers["most"] else total
    if label == "Approval":
        return total + call.observed
    return total


OPERATIONS = kt.Operations(
    version=kt.pin(b"water supply 1"), run=run, select=select, waits=waits,
    roles={"BEFORE": kt.Role(delay=1), "RESERVE": kt.Role(candidate=True),
           "AMOUNT": kt.Role(value_only=True)},
    methods={"Sum": kt.pin(b"left to right, binary64")},
    encode=NUMBER.pack, decode=lambda raw: NUMBER.unpack(raw)[0])


def declared(node, label, **numbers):
    return kt.PutNode(node, kt.Declaration(label, numbers))


FIRST_GRAPH = [
    declared(1, "Source", usual=0.1),
    declared(2, "Source", usual=0.2),
    declared(3, "Source", usual=0.7),
    declared(4, "Sum"),
    declared(5, "Capped", most=0.5),
    declared(6, "Tank"),
    declared(7, "District", least=0.6),
    declared(8, "Approval"),
    declared(9, "Bill"),
    # Two identical connections to one source.
    kt.SetRow(4, [kt.Use(10, 1, "USES", 1.1), kt.Use(11, 1, "USES", 1.1),
                  kt.Use(12, 2, "USES", 3.0)]),
    kt.SetRow(5, [kt.Use(13, 4)]),
    kt.SetRow(6, [kt.Use(14, 6, "BEFORE", 0.9), kt.Use(15, 4, "USES", 0.3)]),
    kt.SetRow(7, [kt.Use(16, 5, "AMOUNT"), kt.Use(17, 3, "RESERVE")]),
    kt.SetRow(8, [kt.Use(18, 7)]),
    kt.SetRow(9, [kt.Use(19, 8, "USES", 2.0), kt.Use(20, 6, "BEFORE")]),
]
STEPS = [
    ("observe", {}),
    # Shows only in the tank, and there only from now on.
    ("edit", [kt.ReplaceUse(kt.Use(14, 6, "BEFORE", 0.8))]),
    ("observe", {1: 0.3, 8: 1.0}),
    # One of two identical connections, behind the cap.
    ("edit", [kt.ReplaceUse(kt.Use(11, 1, "USES", 1.3))]),
    # Now the reserve is not needed any more, and later it is again.
    ("edit", [declared(5, "Capped", most=0.65)]),
    ("observe", {1: -1.0}),
    ("observe", {1: 0.01, 2: 0.02}),
    ("intervene", (1, 4, 0.123)),
    ("observe", {2: STOPS}),
    ("observe", {2: 0.4, 3: 0.9, 8: 0.0}),
    ("restore", (1, 4)),
    ("edit", [kt.InsertUse(9, 0, kt.Use(21, 4, "USES", -0.0)), kt.RemoveUse(10)]),
    ("observe", {3: 5e-324}),
    ("return", None),
    ("observe", {1: 0.3}),
]


class Program:
    def __init__(self, directory, mode):
        path = os.path.join(directory, "graphs")
        self.store = kt.Store.create(path) if mode == "warm" else kt.Store(path)
        self.first = self.store.commit(FIRST_GRAPH, branch="main" if mode == "warm" else None)
        self.branch = None if mode == "cold" else "main"

    def take(self, session, number, step):
        kind, what = step
        print("step", number)
        try:
            if kind == "edit":
                commit = self.store.commit(what, [session.commit], self.branch)
                events = session.revise(commit)
            elif kind == "return":
                events = session.revise(self.first)
            else:
                events = supply(session, step)
            trace(events)
        except kt.OperationRefused as refusal:
            assert isinstance(refusal.__cause__, ValueError)
            print(f"refused {refusal.node} at {refusal.tick}: {refusal.reason}")
        except kt.Stopped:
            print("stopped")
        show(session)


def supply(session, step):
    kind, what = step
    if kind == "observe":
        return session.observe(what)
    return session.intervene(*what) if kind == "intervene" else session.restore(*what)


def trace(events):
    for event in events:
        print("trace", event.tick, event.node, event.outcome)


def show(session):
    print("commit", session.commit.hex())
    for tick in range(session.ticks):
        for node, result in zip(NODES, session.results(tick, NODES)):
            if result is None:
                status, cause, provenance = "unknown", bytes(32), bytes(32)
            else:
                _, waits_for, cause, provenance = result
                status = (NUMBER.pack(result.value).hex() if waits_for is None
                          else " ".join(map(str, waits_for)))
            print(tick, node, status, cause.hex(), provenance.hex())


def main(mode, directory, *rest):
    global running
    saved = os.path.join(directory, "saved")
    program = Program(directory, mode)
    if mode == "warm":
        running = session = kt.Session(program.store, program.first, OPERATIONS)
        for number, step in enumerate(STEPS[:FIRST]):
            program.take(session, number, step)
        session.save(saved, "supply")
    elif mode == "resume":
        running = session = kt.Session.resume(program.store, saved, "supply", OPERATIONS)
        trace(session.settle())
        show(session)
        for number, step in enumerate(STEPS[FIRST:], FIRST):
            program.take(session, number, step)
    else:
        last = int(rest[0])
        running = session = kt.Session(program.store, bytes.fromhex(rest[1]), OPERATIONS)
        # Only what was supplied counts here. The commit has the edits.
        for step in STEPS[:last + 1]:
            if step[0] in ("observe", "intervene", "restore"):
                try:
                    supply(session, step)
                except (kt.OperationRefused, kt.Stopped):
                    pass
        print("step", last)
        show(session)
        for number, step in enumerate(STEPS[last + 1:], last + 1):
            program.take(session, number, step)


if __name__ == "__main__":
    main(*sys.argv[1:])
