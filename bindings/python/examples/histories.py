"""One wrong answer: go back, correct it, and keep both histories.

    python3 histories.py DIRECTORY             learn, correct, compare and save
    python3 histories.py DIRECTORY FROM TO     go on in another process
"""

import struct
import sys

from knotrail import Graph
from learning import DATA, Line

TICKS, WRONG_AT, WRONG = 2000, 6, 160


def bits(values):
    return struct.pack(f">{len(values)}d", *values)


def teach(line, ticks, is_wrong=False):
    for tick in range(line.graph.ticks, line.graph.ticks + ticks):
        x, y = DATA[tick % 4]
        line.experience(x, WRONG if is_wrong and tick == WRONG_AT else y)
    return line


def correct(line):
    """Put the right answer in, and apply the rule again to every tick after it.
    Returns how many values came out different."""
    graph, replaced = line.graph, 1
    with graph.on_demand():
        graph.change(WRONG_AT, {line.y: DATA[WRONG_AT % 4][1]})
        for tick in range(WRONG_AT + 1, graph.ticks):
            for node, value in line.learned(tick - 1).items():
                if bits([value]) != bits([graph.value(node, tick)]):
                    graph.change(tick, {node: value})
                    replaced += 1
    return replaced


def main(path):
    line = teach(Line(), TICKS, is_wrong=True)
    line.graph.save(path, "main")
    for count, tick in ((6, 6), (7, 7)):
        said = line.graph.probe(line.prediction, x=42, tick=tick).value
        print(f"after {count} experiences, x = 42 gives {said:.6f}")

    corrected = Line(line.graph.fork())
    print("values replaced:", correct(corrected))
    corrected.graph.save(path, "corrected")

    clean = teach(Line(), TICKS)
    is_same = all(bits(corrected.graph.values(mine)) == bits(clean.graph.values(its))
                  for mine, its in zip(corrected.graph.nodes, clean.graph.nodes))
    print("the same bits as if the mistake had never been made:", is_same)
    apart = [count for count in range(1, TICKS + 1)
             if abs(ten(line, count) - ten(corrected, count)) >= 0.01]
    print("at least 0.01 apart until experience", apart[-1] + 1)
    print("saved:", ", ".join(Graph.histories(path)))


def ten(line, count):
    a, b = line.after(count)
    return a * 10 + b


def go_on(path, start, name):
    line = Line(Graph.open(path, start))
    print(f"{start} has {line.graph.ticks} experiences")
    teach(line, 100)
    line.graph.save(path, name)
    print(f"{name} has {line.graph.ticks}, and a and b are {line.after(line.graph.ticks)}")


if __name__ == "__main__":
    main(*sys.argv[1:]) if len(sys.argv) == 2 else go_on(*sys.argv[1:])
