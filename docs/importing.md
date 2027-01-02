# Import computations from other formats

> Available, and can change with a minor release. Neither importer crate is published. Names and stored properties will change.

An importer turns a file in another format into an `ordered2` graph. It is a crate of its own that depends on Knotrail. **Nothing about a format, a model architecture or an operation enters the core.** Large arrays stay in their files. The graph refers to them by digest, offset, length, element type and shape.

| Crate | Job |
|---|---|
| [`knotrail-import`](../importers/contract/src/lib.rs) | The contract that every importer shares. It knows no format |
| [`knotrail-vindex3`](../importers/vindex3/src/lib.rs) | Reads VINDEX3 containers |

## What an import is worth

Listing weights is not the same as being able to run a model. Each stage is a type that only its check can create:

| Stage | What is known | How you get there |
|---|---|---|
| **Catalogue** | Which arrays exist and where | `Imported::open` finds no program |
| **Declared** | Operations, their parameters and ordered inputs, and how numbers must be computed | The source states them. An importer never guesses them |
| **Executable** | A provider follows that numerical contract and supports every operation | `Executable::new` |
| **Qualified** | On one history, that provider gave the expected results bit for bit | `Executable::qualify` |

A qualification covers one graph, one provider version and one history. It says nothing about other inputs.

## Try it

From a checkout, point the inspector at a VINDEX3 directory:

```sh
cargo run --release -p knotrail-vindex3 --example inspect -- MODEL.vindex3
```

It says whether the container is only a catalogue, what it holds and what was not interpreted. Add `--verify` to read all weights and check their digests.

**Expect a catalogue for ordinary VINDEX3 files.** They describe an architecture and declare no operations. Only the experimental `tensor-rows/1` declaration does.

## Run an imported program

You supply the operations as a `Provider`, which is [`Operations`](compute.md) plus two questions: do you follow this numerical contract, and can you run this operation?

```rust,ignore
let container = Container::open("model.vindex3")?;
container.verify()?;
let edits = container.model().edits()?;
// Commit the edits and open the graph as usual, then:
let ready = Executable::new(&graph, provider)?;
let mut session = ready.start(&graph, limits)?;
session.observe(&graph, inputs)?;
session.demand(&graph, 0, [ready.output()])?;
```

There is no second engine. The session is the one from `compute`, so its cache, [budgets, stops](compute.md#what-a-call-may-spend) and incremental reruns apply. The [tests](../importers/vindex3/tests/run.rs) hold a complete provider. In them, replacing one weight file reruns the file, its tensor and the one operation that reads it.

## What the graph looks like

| Occurrence | Uses, in order |
|---|---|
| `Operation` | `DEPENDS_ON` each operand, repeats included, then `USES` each tensor |
| `Tensor` | `STORED_IN` its segment |
| `Segment` | None. Holds path, length and digest |
| `Program` | `OUTPUT`. Holds the numerical contract |
| `Source` | `DECLARES` every segment and the program. Holds the digests of the metadata |

An operation keeps the number it has in the source. Segments and tensors are identified by a digest of their names. Adding an operation, operand or tensor therefore renames nothing. The identity of the whole graph covers the source files too, so it changes when they are written differently.

## What VINDEX3 import refuses

- Index versions other than 4, system graphs other than 6, and any requirement it does not know.
- Next to a program: anything it did not interpret, also what an object says besides its encodings. In a catalogue the same things are listed as `uninterpreted`, a field of an object as `objects.` and its name.
- Fields it does not know in a program or segment header, names given twice at any depth, and parameters it cannot keep exactly. A number with a fraction or an exponent becomes the nearest binary64. A whole number is kept only if it fits 64 bits.
- Operation numbers from 2^31 on, whose uses could not be told from derived identities.
- A file name that is more than one plain name or holds a colon, and anything in place of a file that is not one, such as a pipe.
- Operations that read a later one, names that fit two tensors, gaps in a segment, and lengths or digests that contradict each other.

Opening reads metadata and headers. Only `verify` reads the weights. Matching digests show that a container agrees with itself, not who made it. Files must not change while they are in use.

## Evidence

- Tests write small containers from scratch. They cover order, repeats, stable names, 42 kinds of contradiction or unknown declaration, and files cut at every length. 17 of 17 planted faults are caught.
- By hand, 11 conformance containers of LARQL were imported and verified in full.
- By hand, the metadata of Glimmer that QLM keeps gave a graph of 1,334 operations, 731 tensors and 1,645 dependencies in 12 ms. Every ordered operand list equals the source. The weights were not present, so nothing was verified or run.
- By hand, the inspector read real catalogues of GPT-1 (194 tensors), Qwen3 0.6B and Qwen3 1.7B (311 each). All weights matched their digests. As catalogues they declare no operations.

## Not done yet

- **No real model has run on this engine through an importer.** Only the small program in the tests has. The earlier Glimmer experiment ran its numbers in LARQL's runtime.
- A tensor's element type and length are not compared, because element types belong to the provider.
- Changing one array in a segment reruns everything that reads that segment.
- Removing something from a source needs its own edits. Importing again over an earlier commit only adds and replaces.
- Workbench and the CLI cannot import. GGUF comes next. See the [roadmap](../roadmap.md#computational-graph-interoperability).
