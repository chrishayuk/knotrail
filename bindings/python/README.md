# Knotrail

An embedded, versioned computational graph engine. Change an input, and only the operations that depend on it run again. Every graph and result keeps its history.

```sh
pip install knotrail
```

The package brings the engine, which is written in Rust, as one native library. It needs no other package, no Rust and no settings. It is young, and its interface will still change.

```python
from knotrail import Graph

graph = Graph()
x = graph.input("x")
y = 3 * x + 7                               # builds the graph, computes nothing

print(graph.run(y, x=10), graph.work.ran)   # 37.0 5
print(graph.run(y, x=20), graph.work.ran)   # 67.0 2: only what reads x
```

You can go back and change what came earlier, ask what if, fork a history, save it and go on in another process. [The guide](https://github.com/chrishayuk/knotrail/blob/main/docs/python.md) shows each of these. `Graph` does arithmetic on single numbers. For operations of your own, [`Store` and `Session`](https://github.com/chrishayuk/knotrail/blob/main/docs/bindings.md) call your Python function for every node that has to run.

Where no wheel fits, pip builds the library from source, which needs [Rust](https://rustup.rs), a C compiler and a connection to crates.io.

[Guide](https://github.com/chrishayuk/knotrail/blob/main/docs/python.md) · [Source](https://github.com/chrishayuk/knotrail) · Apache-2.0. The licences of what is compiled in are in `knotrail/licenses`.
