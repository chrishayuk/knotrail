# Knotrail outside Rust

[Computation](compute.md) · [Storage](ordered2.md) · [Conformance](conformance.md)

**Prototype. The requests will change.** [`bindings/c`](../bindings/c/src/lib.rs) builds a shared library with two C functions. [`bindings/python`](../bindings/python/knotrail/__init__.py) is a Python package on top of it that needs only the standard library. Neither is published.

```sh
bindings/check.sh
```

This builds the library, runs the tests and shows which file `KNOTRAIL_LIBRARY` has to name. A program looks like this:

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
with kt.Store.create("graphs") as store:
    commit = store.commit([
        kt.PutNode(1, kt.Declaration("Meter")), kt.PutNode(2, kt.Declaration("Bill")),
        kt.SetRow(2, [kt.Use(id=1, target=1, weight=0.3)])], branch="main")
    session = kt.Session(store, commit, operations)
    session.observe({1: 100.0})
    session.intervene(0, 1, 50.0)
    print(session.result(0, 2).value)
    session.save("saved", "bill")
```

## The boundary

| C function | What it does |
|---|---|
| `knotrail_call(request, length, callback, context, reply)` | Answers one request |
| `knotrail_free(reply)` | Frees that reply and leaves it empty |

The host supplies the third function. The library calls it to run an operation: `callback(context, request, length, reply)`.

Every request and reply is one JSON object, so a new request needs no new C function and every language can write it. Values, digests and segments are lower-case hex. So are the eight bytes of a float, highest first, and nothing is rounded. A reply holds `done` or `refused`. A refusal has a `kind` and a `message`, and where it applies the `node` and `tick` as fields of their own.

| `do` | For |
|---|---|
| `create`, `open`, `close` | A new repository, one that is there, or without a path a store in memory. `close` also ends a session |
| `commit`, `merge`, `import`, `attach` | New commits, an ordered1 snapshot, or a finished segment |
| `heads`, `branch` | Branches of a repository |
| `describe`, `nodes`, `row`, `verify` | Reading a commit in order, and checking its history |
| `session`, `resume`, `save` | Starting, continuing and keeping a computation |
| `observe`, `intervene`, `revise`, `settle` | Changing it. Each says what happened to every operation it looked at |
| `results`, `describe_session` | Values, waiting, causes and provenance |
| `stop`, `is_stopped` | Ending the change that is running. A stop that comes before the change has begun is lost |

An operation gets its label, properties, ordered inputs and observation. It can also pick candidates and say what it waits for. What a use means, such as its delay, and which method carries out an operation are declared by label when the session starts, because the engine asks that of every use.

## Who owns what

- **Memory.** A request belongs to its writer, and the reader copies it before returning. A reply of the library belongs to the caller until `knotrail_free`. A reply of the host stays the host's. It must stay unchanged until the library asks again or returns.
- **Handles** are numbers that are never given twice, not pointers. One that was closed is refused. Closing during a call lets that call end first. In Python the last reference closes. Do not use a handle after a fork.
- **Threads.** Any thread may call. The callback runs on the thread that called, and only until that call returns. A session has one worker, because the callback takes Python's lock and others would only wait. A second call on a session, also one from its own operation, is refused as `Busy` instead of waiting for itself. The same goes for a commit while a session of that store computes. Reading and other sessions go on.
- **Exceptions.** What an operation raises ends the change, which leaves the session as it was. Python then raises `OperationRefused` with it as the cause. `KeyboardInterrupt` comes through as itself.
- **Panics** become the refusal `Panicked`. What the call had locked for a change is refused from then on.

All unsafe code is in [one file](../bindings/c/src/boundary.rs), with the reason why it is sound.

## A contract for accelerated operations

Knotrail has no kernels. A consumer that uses a GPU, SIMD or a library states the following and is held to it by [`version` and `method`](compute.md#which-method-made-a-result). The engine compares these names. It cannot see whether they are true.

| | What the consumer promises |
|---|---|
| **Precision** | The number format of inputs, intermediate results and output, the rounding, and what happens to subnormal numbers, NaN and signed zero. "Close enough" is not a contract. Equal means equal bytes |
| **Determinism** | The same method gives the same bytes for the same inputs, on every machine that uses its name. If the order of a reduction, the number of threads or the batch changes a bit, it is fixed or part of the name. A method that cannot promise this may not be used |
| **Version** | Covers the code that all operations share and every table, weight file or seed they read. A new one makes everything run again |
| **Method** | Covers how one operation is carried out: kernel and its version, device family, precision, layout, batch size. A new one runs only the operations concerned again, and what follows from them. Both names are fixed while a session is open |
| **Memory** | Inputs belong to the engine and are only valid during the call. Device memory belongs to the consumer. The result is complete and copied out before the operation returns. Nothing writes to it later |
| **Cancellation** | A long operation asks `is_stopped` between pieces of work. Once it is true, the consumer ends or waits for what it started on the device and returns anything. That is thrown away |
| **Refusal** | Out of memory, a lost device or an input outside the promised range is an error, never an approximate result |

**Falling back is a change of method, not a detail of a run.** An operation that quietly uses the processor when the device fails gives a result under the wrong name. A later run would find it and take it for the device's. So the operation refuses, the change is undone, and the consumer continues from the last save with the other method's name. If the fallback gives the same bytes for every input, and that was shown, both may have one name.

The [example](../bindings/python/tests/test_methods.py) adds 0.1, 0.2, 0.3 and -0.6. From left to right in binary64 that gives another number than rounding once at the end.

| After falling back | Result | Cause | Runs again |
|---|---|---|---|
| The sum | Differs | Differs | Yes. Nothing of the first method is used |
| An audit that reads its history | | Differs | Yes |
| A copy that reads its value alone | Differs | Differs | Yes. If the sums had equal bytes, it would not |

Even with equal bytes the sum has another cause. Going back to the first method finds its old results in the archive, under their own cause.

What the names cannot do: `Operations::method` is asked per occurrence, but these bindings only set it per label. And nothing notices a wrong name, unless `Session::check` runs in Rust and happens to compute different bytes.

## What was checked

The Python tests read the [grid and the pinned history](conformance.md), build all later commits of that history again from edits, and get the same digests. They also run the [goal 4 sequence](../roadmap.md#goal-4-acceptance-test) on a small water supply. After each of 15 steps, all values, waits, causes, provenance and the trace equal those of a [Rust program](../bindings/c/examples/sequence.rs) that does the same without the boundary. A new process that starts from nothing after any step, and goes on from there, agrees too. Each of the two resumes what the other one saved.

Costs on an M3 Max with a load of 88 to 136 on 16 cores, in a release build, from [`measure.py`](../bindings/python/measure.py). All include Python's own work:

| | Fastest | Median |
|---|---:|---:|
| A request that does nothing | 5.7 µs | 12 µs |
| Read one result | 17 µs | 44 µs |
| Run one of 2,000 operations with one input of 8 bytes | 30 µs | 80 µs |
| The same with one operation and 1 KB, in and out | 64 µs | 67 µs |
| With 1 MB | 19 ms | 62 ms |

So the boundary suits operations that take much longer than 80 µs and have small values. In a million calls, a sixteenth of them refused, resident memory went from 26.3 to 27.1 MB in the first quarter and grew by 0.1 MB in the other three.

## What is missing

- Notes on commits, topics, budgets, probes, evolution, `skip_provenance`, demanding single results, withdrawing observations, replacing regions and compaction.
- An operation gets all its inputs at once, so every one counts as looked at. A result is never kept because an input [was not looked at](compute.md#inputs-that-were-not-looked-at).
- Values cross as hex inside JSON. For large ones, let the value name a resource that the consumer keeps.
- An installable Python package, Windows, and other languages.
