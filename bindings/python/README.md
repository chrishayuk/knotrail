# Knotrail

An embedded, versioned computational graph engine. Change an input, and only the operations that depend on it run again. Every graph and result keeps its history.

```sh
pip install knotrail
```

The package brings the engine, which is written in Rust, as one native library. It needs no other package, no Rust and no settings. It is young, and its interface will still change.

```python
import knotrail as kt

def run(call):
    if call.observed is not None:
        return call.observed
    return sum(given.value * given.use.weight for given in call.inputs)

operations = kt.Operations(
    version=kt.pin(b"bill 1"), run=run,
    encode=lambda number: number.hex().encode(),
    decode=lambda raw: float.fromhex(raw.decode()))
with kt.Store() as store:
    commit = store.commit([
        kt.PutNode(1, kt.Declaration("Meter")), kt.PutNode(2, kt.Declaration("Bill")),
        kt.SetRow(2, [kt.Use(id=1, target=1, weight=0.3)])])
    session = kt.Session(store, commit, operations)
    session.observe({1: 100.0})
    session.intervene(0, 1, 50.0)
    print(session.result(0, 2).value)
```

Where no wheel fits, pip builds the library from source, which needs [Rust](https://rustup.rs), a C compiler and a connection to crates.io.

[Guide](https://github.com/chrishayuk/knotrail/blob/main/docs/bindings.md) · [Source](https://github.com/chrishayuk/knotrail) · Apache-2.0. The licences of what is compiled in are in `knotrail/licenses`.
