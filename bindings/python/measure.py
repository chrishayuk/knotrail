"""What crossing the boundary costs, and whether anything leaks.

KNOTRAIL_LIBRARY=... PYTHONPATH=bindings/python python3 bindings/python/measure.py [CALLS]
"""

import gc
import os
import statistics
import subprocess
import sys
import time

import knotrail as kt

OPERATIONS = 2_000
ROUNDS = 9
QUARTERS = 4


def resident():
    """Resident memory in KB."""
    asked = ["ps", "-o", "rss=", "-p", str(os.getpid())]
    return int(subprocess.run(asked, stdout=subprocess.PIPE, check=True).stdout)


def micros(run, count, rounds=ROUNDS):
    """The fastest and the median time for one of `count`."""
    times = []
    for _ in range(rounds):
        start = time.perf_counter()
        run()
        times.append((time.perf_counter() - start) / count * 1e6)
    return f"{min(times):9.1f} {statistics.median(times):9.1f}"


def graph(store, count):
    """One occurrence that `count` others read."""
    edits = [kt.PutNode(1, kt.Declaration("Source"))]
    for node in range(2, count + 2):
        edits += [kt.PutNode(node, kt.Declaration("Reader")), kt.SetRow(node, [kt.Use(node, 1)])]
    return store.commit(edits)


def first_input(call):
    return call.inputs[0].value if call.inputs else b"1"


def costs(store):
    print(f"{'us':36}  fastest    median")
    session = kt.Session(store, graph(store, 1), kt.Operations(bytes(32), lambda call: b"12345678"))
    session.observe()

    def repeat(what):
        return lambda: [what() for _ in range(OPERATIONS)]

    print(f"{'a request that does nothing':36}",
          micros(repeat(lambda: session._call("is_stopped")), OPERATIONS))
    print(f"{'read one result':36}", micros(repeat(lambda: session.result(0, 2)), OPERATIONS))
    values = [bytes([number]) * 8 for number in range(256)]
    wide = kt.Session(store, graph(store, OPERATIONS),
                      kt.Operations(bytes(32), first_input))
    wide.observe()
    turn = iter(values)
    print(f"{f'run one of {OPERATIONS} readers of 8 bytes':36}",
          micros(lambda: wide.intervene(0, 1, next(turn)), OPERATIONS))
    for size in (1 << 10, 1 << 20):
        turn = iter(values)
        print(f"{f'run one reader of {size} bytes':36}",
              micros(lambda: session.intervene(0, 1, next(turn) * (size // 8)), 1))


def leaks(store, calls):
    commit = graph(store, 1)

    def run(call):
        if call.observed == b"bad":
            raise ValueError
        return first_input(call)

    session = kt.Session(store, commit, kt.Operations(bytes(32), run), remembered=0)
    session.observe()
    done = 0
    print(f"{'calls either way':>20} {'resident KB':>12}")
    for quarter in range(QUARTERS + 1):
        while done < calls * quarter // QUARTERS:
            # 9 requests, and 7 runs: 1, 1, 2 and 1 here, 2 in the other session.
            for value in (b"a" * 1000, b"b" * 1000):
                session.intervene(0, 1, value)
            session.restore(0, 1)
            session.result(0, 2)
            session.results(0, [1, 2])
            try:
                session.observe({1: b"bad"})
            except kt.OperationRefused:
                pass
            other = kt.Session(store, commit, session._operations)
            other.observe()
            other.close()
            done += 16
        gc.collect()
        print(f"{done:20} {resident():12}")


if __name__ == "__main__":
    with kt.Store() as memory:
        if len(sys.argv) > 1:
            leaks(memory, int(sys.argv[1]))
        else:
            costs(memory)
