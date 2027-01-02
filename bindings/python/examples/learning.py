"""A graph of a * x + b, and a rule that learns a and b from examples.

The rule is a few lines here, outside the package. It keeps no numbers of its own:
it reads what happened from the graph, and what it learns goes in at the next tick.
"""

from knotrail import Graph

RATE = 0.05
DATA = [(1, 10), (2, 13), (3, 16), (4, 19)]  # y = 3 * x + 7, which it is never told.


class Line:
    def __init__(self, graph=None):
        """A new line, or one that goes on with a graph that was saved or forked."""
        self.graph = graph or self.build()
        self.x, self.y, self.a, self.b, self.prediction, self.error = (
            self.graph[name] for name in ("x", "y", "a", "b", "prediction", "error"))

    @staticmethod
    def build():
        graph = Graph()
        x, y = graph.input("x"), graph.input("y")
        a, b = graph.parameter("a"), graph.parameter("b")
        prediction = (a * x + b).named("prediction")
        (y - prediction).named("error")
        return graph

    def learned(self, tick):
        """The whole rule: a and b after what happened at a tick. Without an answer
        there, nothing is learned."""
        value = self.graph.value
        error = value(self.error, tick, default=None)
        if error is None:
            return {}
        return {self.a: value(self.a, tick) + RATE * error * value(self.x, tick),
                self.b: value(self.b, tick) + RATE * error}

    def experience(self, x, y=None):
        """See an example, or without y be asked. Returns what was predicted."""
        given = {self.x: x} if y is None else {self.x: x, self.y: y}
        if self.graph.ticks:
            given.update(self.learned(self.graph.ticks - 1))
        tick = self.graph.observe(given)
        return self.graph.value(self.prediction, tick)

    def after(self, count):
        """a and b after so many experiences."""
        learned = self.learned(count - 1)
        return learned[self.a], learned[self.b]


def main():
    line, near = Line(), None
    for count in range(1, 2001):
        predicted = line.experience(*DATA[(count - 1) % 4])
        a, b = line.after(count)
        if near is None and abs(a - 3) < 0.01 and abs(b - 7) < 0.01:
            near = count
        if count in (1, 2, 3, 4, 1000, 2000):
            print(f"{count:5}  predicted {predicted:9.4f}   a {a:.6f}   b {b:.6f}")
    print("within 0.01 of 3 and 7 after", near, "experiences")
    for x in (10, 1000, -20):
        print(f"x = {x:5}   predicts {line.experience(x):12.6f}")


if __name__ == "__main__":
    main()
