"""3 * x + 7, run three times. Only what a change affects runs again."""

from knotrail import Graph

graph = Graph()
x = graph.input("x")
y = 3 * x + 7

print(graph.run(y, x=10), graph.work)
print(graph.run(y, x=20), graph.work)

graph.swap(y)  # 7 + 3 * x: another graph, and the same number.
print(graph.run(y), graph.work)
