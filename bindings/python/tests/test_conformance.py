"""The declared fixtures: the grid of docs/conformance.md and the pinned history."""

import os
import unittest

import knotrail as kt

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../..")
GRID = bytes.fromhex("7a39d372347530a61260636f63fe9b30c648cd2ba425171c66274313d4657a77")
MASK = (1 << 64) - 1
GROWN = 1100


def content(name):
    with open(os.path.join(ROOT, name), "rb") as file:
        return file.read()


def scatter(number):
    return (number * 0x9E3779B97F4A7C15 & MASK) >> 17


def use(number, target, weight, **properties):
    return kt.Use(number, target, "USES", weight, number % 3, properties, number)


def declare(number, label, **properties):
    return kt.PutNode(number, kt.Declaration(label, properties, number))


def every_type():
    resource = kt.Resource(bytes([7]) * 32, MASK)
    return [
        declare(3, "Everything", yes=True, no=False, least=-(1 << 63), most=kt.Uint(MASK),
                zero=-0.0, text="naïve", bytes=b"\0\xff", _file=resource),
        declare(MASK, "Last"),
        kt.InsertUse(3, 0, use(MASK, MASK, -0.0, yes=True, no=False))]


def growth():
    owners = range(100, 100 + GROWN)
    edits = [declare(owner, "Op", n=kt.Uint(scatter(owner))) for owner in owners]
    for owner in owners:
        edits.append(kt.SetRow(owner, [
            use(1000 + owner * 4 + slot, 100 + scatter(owner * 4 + slot) % GROWN, slot / 8)
            for slot in range(owner % 5)]))
    return edits


LEFT = [kt.RemoveUse(1), kt.InsertUse(2, 0, use(50, 5, 2.0)), kt.InsertUse(2, 1, use(51, 5, 2.0)),
        kt.ReplaceUse(use(3, 3, 1.25, why="moved"))]
RIGHT = [kt.RemoveNode(MASK), kt.RemoveUse(MASK), declare(1, "Given"),
         kt.SetRow(100 + GROWN - 1, [])]
MOVES = [kt.InsertUse(2, 2, use(50, 1, 4.0)), kt.RemoveUse(50), kt.SetRow(77, [])]


def spelled(name, value):
    """As in tests/data/ordered2-typed.txt."""
    if isinstance(value, bool):
        return f"  {name} bool {str(value).lower()}"
    if isinstance(value, kt.Uint):
        return f"  {name} uint {value}"
    if isinstance(value, int):
        return f"  {name} int {value}"
    if isinstance(value, float):
        return f"  {name} float {kt._library.bits(value)}"
    if isinstance(value, str):
        return f"  {name} text {value.encode().hex()}"
    if isinstance(value, bytes):
        return f"  {name} bytes {value.hex()}"
    return f"  {name} resource {value.pin.hex()} {value.length}"


def listing(store, commit):
    lines = []

    def add(start, declared):
        lines.append(f"{start} {declared.origin} {declared.label}")
        lines.extend(spelled(*pair) for pair in declared.properties.items())

    for node in store.nodes(commit):
        add(f"node {node.id}", node)
        for slot, used in enumerate(store.row(commit, node.id)):
            weight = kt._library.bits(used.weight)
            add(f"use {slot} {used.id} {used.target} {used.port} {weight}", used)
    return lines


class Conformance(unittest.TestCase):
    def test_the_grid_keeps_both_wires_to_one_station(self):
        grid = content("workbench/Fixtures/grid.ktr")
        self.assertEqual((len(grid), kt.pin(grid)), (1916, GRID))
        with kt.Store() as store:
            commit = store.import_snapshot(grid, GRID)
            graph = store.graph(commit)
            self.assertEqual((graph.nodes, graph.uses), (12, 16))
            self.assertEqual([used.target for used in store.row(commit, 1)], [4, 4, 5])
            with self.assertRaises(kt.Stale):
                store.import_snapshot(grid, kt.pin(b"another"))
            with self.assertRaises(kt.Refused):
                store.import_snapshot(grid[:-1])

    def test_the_pinned_history_reads_and_builds_the_same(self):
        summary = content("tests/data/ordered2-history.txt").decode().splitlines()
        first, *commits = [line.split() for line in summary]
        segment = content("tests/data/ordered2-history.seg")
        pins = [bytes.fromhex(line[1]) for line in commits]
        with kt.Store() as store:
            with self.assertRaises(kt.Damaged):
                store.attach(segment, pins[0])
            damaged = bytearray(segment)
            damaged[len(segment) // 2] ^= 1
            with self.assertRaises(kt.Refused):
                store.attach(bytes(damaged), bytes.fromhex(first[1]))
            store.attach(segment, bytes.fromhex(first[1]))
            self.assertEqual(store.verify(pins[-1]), len(pins))
            for pin, line in zip(pins, commits):
                graph = store.graph(pin)
                self.assertEqual(line[2:], [f"parents={len(graph.parents)}",
                                            f"occurrences={graph.nodes}", f"uses={graph.uses}"])
            typed = content("tests/data/ordered2-typed.txt").decode().splitlines()
            self.assertEqual(listing(store, pins[1]), typed)

            built = [pins[0]]
            for edits, parent in ((every_type(), 0), (growth(), 1), (LEFT, 2), (RIGHT, 2)):
                built.append(store.commit(edits, [built[parent]]))
            built.append(store.merge(built[3], built[4]))
            built.append(store.commit([], [built[5]]))
            built.append(store.commit(MOVES, [built[6]]))
            self.assertEqual(built, pins)


if __name__ == "__main__":
    unittest.main()
