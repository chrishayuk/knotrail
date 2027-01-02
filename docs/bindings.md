# Knotrail outside Rust

[Computation](compute.md) · [Storage](ordered2.md) · [Conformance](conformance.md)

To use Knotrail from Python, begin with [its guide](python.md). This page is about what is underneath: the boundary itself and the engine's own calls.

**Prototype. The requests will change.** [`bindings/c`](../bindings/c/src/lib.rs) builds a shared library with two C functions. [`bindings/python`](../bindings/python/knotrail/__init__.py) is a Python package on top of it that needs only the standard library. Neither is published. How the package is built and what is left to do before that is in [the Python package](python-packaging.md).

```sh
bindings/check.sh
```

This builds the library, runs the tests and shows which file `KNOTRAIL_LIBRARY` has to name. Python 3.9 or newer is needed. A program looks like this:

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
    session.save("bill")
```

## The boundary

| C function | What it does |
|---|---|
| `knotrail_call(request, length, callback, context, reply)` | Answers one request |
| `knotrail_free(reply)` | Frees that reply and leaves it empty |

The host supplies the third function. The library calls it to run an operation: `callback(context, request, length, reply)`.

Every request and reply is one JSON object, so a new request needs no new C function and every language can write it. Values, digests and segments are lower-case hex. So are the eight bytes of a float, highest first, and nothing is rounded. A field that a request does not have is refused by its name, so a misspelt one is not taken for one left out.

| `do` | For |
|---|---|
| `format` | Agreeing on the format of requests, now 2. The package asks when it loads the library, and either side refuses another number and names both |
| `version` | The version of the library. The package refuses every other than its own, and one that does not know this request |
| `create`, `open`, `close` | A new repository, one that is there, or without a path a store in memory. `close` also ends a session |
| `commit`, `merge`, `attach` | New commits, or a finished segment |
| `heads`, `branch` | Branches of a repository. A new one starts at the tip of another, or at any published commit |
| `describe`, `nodes`, `row`, `verify` | Reading a commit in order, and checking its history |
| `session`, `resume`, `save` | Starting, continuing and keeping a computation. `save` writes to the repository of its store, or to the `store` that it names. From then on the session keeps that place and that name |
| `copy` | Another session that was told the same and is saved nowhere. It takes the results that the first one holds, each only if its cause and provenance are the same there. Nothing runs, unless the host decides what is selected or waited for |
| `observe`, `intervene`, `revise`, `settle`, `demand` | Changing it, or computing what is not known yet. Each says what happened to every operation it looked at |
| `replace` | Several interventions as one change. Nothing is computed with only some of them, and a refusal leaves none |
| `saved` | How many entries a saved session has and the digest of the last one, to see whether somebody else saved there. `save` refuses that by itself, as `stale` |
| `probe` | Trying several changes together, and taking them back. With `blockers`, every effect that waits says where that starts |
| `trial` | Comparing a graph with an edited one that replaces a region, on cases that the caller supplies. Until it ends, everybody else who needs the store is refused as `busy` |
| `configure` | Computing with each change or on demand, and the most that each change may take |
| `spent` | What the last change took, logically and physically. For `replace` that is all its values together |
| `results`, `blockers`, `replaced`, `describe_session` | Values, waiting and where it starts, where a value was put in place of a result, causes and provenance |
| `stop`, `is_stopped` | Ending the change that is running. A stop that comes before the change has begun is lost |

A reply holds `done` or `refused`. A refusal has one of these kinds, a `message`, and where the last column says so more fields. Python has an exception for each.

| `kind` | Refused because of | Also has |
|---|---|---|
| `request`, `format`, `closed`, `busy`, `panicked` | How the call was made | With `format`: `library`, `caller` |
| `unsupported`, `stale`, `damaged`, `unread`, `invalid`, `missing`, `incomplete`, `lost`, `limit`, `conflict` | The graph or its history. `missing`: it is not there. `incomplete`: the store lacks a part, so nobody can tell. `lost`: a result that can be computed again | With `conflict`: `places` |
| `no_file`, `file_exists`, `file`, `database`, `committed` | A file. After `committed` everything was written, and the file has been moved or replaced since | |
| `contract`, `unpublished` | A saved session, or one that is to be saved. `contract`: another version of the operations or the values. `unpublished`: a commit that it followed is on no branch | With `unpublished`: `commit` |
| `absent`, `stranded`, `foreign` | What a change or an operation names | `node`, `tick`, and with `absent` `what` it is |
| `misfit` | Edits that do not replace a region and nothing else | `what`, `id` |
| `operation` | What the host answered or raised | `node`, `tick`, `reason` |
| `cycle`, `operations`, `budget`, `no_progress`, `stopped`, `other_graph` | The computation as a whole. `no_progress`: a limit is too small for the next step alone | With `no_progress`: `tick`, if there is one |
| `other` | Something that this version of the boundary has no name for yet | |

An operation gets its label, properties, ordered inputs and observation. It can also pick candidates and say what it waits for. What a use means, such as its delay, and which method carries out an operation are declared by label when the session starts, because the engine asks that of every use.

## Who owns what

- **Memory.** A request belongs to its writer, and the reader copies it before returning. A reply of the library belongs to the caller until `knotrail_free`. A reply of the host stays the host's. It must stay unchanged until the library asks again or returns.
- **Handles** are numbers that are never given twice, not pointers. They are the same for the whole process and protect nothing: whoever guesses one can close it. One that was closed is refused. Closing during a call lets that call end first. In Python the last reference closes. Do not use a handle after a fork.
- **Threads.** Any thread may call. The callback runs on the thread that called, and only until that call returns. A session has one worker, because the callback takes Python's lock and others would only wait.- **Waiting and `Busy`.** Reading a store, committing to it and starting sessions wait for each other, since none of them asks the host anything. Two things are refused as `Busy` instead: a second call on a session, and a commit while a session of that store computes. The caller may be an operation of that session, or a thread that such an operation waits for, and would wait for itself. From elsewhere, try again. In a debug build, four threads that read and four that commit made 24,000 calls without a refusal. Against one session that changes without a pause, 25% of 1,400 tries to commit were refused, and against two 28% of 1,239.
- **Exceptions.** What an operation raises ends the change, which leaves the session as it was. Python then raises `OperationRefused` with it as the cause. `KeyboardInterrupt` comes through as itself.
- **Panics** become the refusal `Panicked`. What the call had locked for a change is refused from then on.
- **Null and lengths.** Without a place for the reply, nothing is done. A length that no memory can have is refused.

Outside the tests, all unsafe code is in [one file](../bindings/c/src/boundary.rs), with the reason why it is sound.

## A contract for accelerated operations

Knotrail has no kernels. A consumer that uses a GPU, SIMD or a library states the following and is held to it by [`version` and `methods`](compute.md#which-method-made-a-result). The engine compares these names. It cannot see whether they are true.

| | What the consumer promises |
|---|---|
| **Precision** | The number format of inputs, intermediate results and output, the rounding, and what happens to subnormal numbers, NaN and signed zero. "Close enough" is not a contract. Equal means equal bytes |
| **Determinism** | The same method gives the same bytes for the same inputs, on every machine that uses its name. If the order of a reduction, the number of threads or the batch changes a bit, it is fixed or part of the name. A method that cannot promise this may not be used |
| **Version** | Covers the code that all operations share and every table, weight file or seed they read. **Also how the host writes a value as bytes,** because the library sees only bytes. A saved session is refused under a new one, by name |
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

Even with equal bytes the sum has another cause. Going back to the first method finds its old results among the saved ones, under their own cause.

What the names cannot do: In Rust a method is named per occurrence, but these bindings only set it per label. The name of all of them follows from what was declared. And nothing notices a wrong name, unless `Session::check` runs in Rust and happens to compute different bytes.

## What was checked

The tests are evidence for three different things:

| Claim | Compared with |
|---|---|
| **Results are right** | A [plain Python evaluation](../bindings/python/tests/plain.py) that shares nothing with the engine and works out every tick again after each step. It covers the 15 steps below, and three random histories of 400 steps with delays of up to three ticks, chosen and pending inputs, observations, replacements and edits. Values and what waits are equal. It knows no causes |
| **The boundary loses nothing** | A Rust program on the same engine, for values, waits, causes, provenance and traces. A fault in the engine would be in both |
| **Stored graphs are what they were** | Digests and listings recorded in this repository |

They are not evidence for a real accelerator, for a second reader of the storage format, since Python reads through the library, or for speed on other machines.

The Python tests read the [grid and the pinned history](conformance.md), build all later commits of that history again from edits, and get the same digests. They also run the [goal 4 sequence](../roadmap.md#goal-4-acceptance-test) on a small water supply. After each of 15 steps, all values, waits, causes, provenance and the trace equal those of a [Rust program](../bindings/c/examples/sequence.rs) that does the same without the boundary. A new process that starts from nothing after any step, and goes on from there, agrees too. Each of the two resumes what the other one saved.

Costs on an M3 Max with a load of 84 to 90 on 16 cores, in a release build, three runs of nine rounds, from [`measure.py`](../bindings/python/measure.py). All include Python's own work:

| | Fastest | Median of each run |
|---|---:|---:|
| A request that does nothing | 5.5 µs | 6 to 22 µs |
| Read one result | 11 µs | 29 to 76 µs |
| Run one of 2,000 operations with one input of 8 bytes | 26 µs | 95 to 125 µs |
| The same with one operation and 1 KB, in and out | 57 µs | 62 to 65 µs |
| With 1 MB | 17 ms | 50 to 116 ms |

So the boundary suits operations that take much longer than 125 µs and have small values. In a million calls, a sixteenth of them refused, resident memory went from 26.3 to 27.1 MB in the first quarter and grew by 0.1 MB in the other three.

## What is missing

- Notes on commits, topics, evolution, `skip_provenance`, withdrawing observations, receipts and tolerances of replacements, and compaction.
- An operation gets all its inputs at once, so every one counts as looked at. A result is never kept because an input [was not looked at](compute.md#inputs-that-were-not-looked-at).
- Values cross as hex inside JSON. For large ones, let the value name a resource that the consumer keeps.
- A [published Python package](python-packaging.md), Windows, and other languages.
