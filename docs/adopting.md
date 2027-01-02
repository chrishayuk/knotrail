# Replace your own graph structures

You can use parts of Knotrail inside an application that keeps its own graph, without storing anything in Knotrail. These modules have no dependencies and need no feature:

```toml
[dependencies]
knotrail = { version = "0.7.7", default-features = false }
```

| You keep | Replace it with | What you still decide |
|---|---|---|
| Who refers to a node, in order of arrival | [`linked::Incoming`](architecture.md#uses-in-order-of-arrival) | When a use arrives and leaves |
| Outgoing uses by relationship | [`linked::Outgoing`](architecture.md#outgoing-uses-by-relationship) | What counts as a relationship |
| Both of these, kept in step by hand | [`linked::Linked`](architecture.md#both-directions-together) | Everything else that belongs to a node, and the limits |
| Attributes, and who holds a value | [`attributes::Attributes`](architecture.md#attributes-and-who-holds-a-value) | What an attribute and a value are |
| A journal that takes edits back | [`undo::attempt`](architecture.md#edits-in-place-that-can-be-taken-back) | How to undo each kind of edit |
| A search for everything that some nodes reach | [`walk::walk`](architecture.md#what-some-nodes-reach) | Neighbours, where to stop, and the budget |
| A check that links form one line | [`chain::follow`](architecture.md#one-line-in-the-order-of-its-links) | Which nodes belong to it |
| Numeric features of nodes | [`rows::Rows`](architecture.md#one-row-of-values-per-owner) | Which values are valid |
| Inverted index whose order of values matters | [`postings::Postings`](architecture.md#values-in-order-of-arrival) | Weights, and when a value gives up its place |
| Interned names | [`names::Names`](architecture.md#numbers-for-names) | How wide a stored number is |
| Closing a temporary region | [`compact::keep`](architecture.md#keep-part-of-the-newest-nodes) | What to keep, and moving the data |
| A cycle check before writing | [`acyclic::closes_cycle`](architecture.md#would-a-plan-close-a-cycle) | What a dependency is, and the budget |

How far you can rely on them differs. **This is the only place that says so. Other pages refer to it.**

| | Modules | What you can count on |
|---|---|---|
| **Settled, for 0.8** | `undo`, `rows`, `chain`, and `Incoming`, `Outgoing` and `Related` in `linked` | Code that uses them keeps compiling and means the same in every 0.8 release. New functions can be added, and are settled only once an application runs on them. For `Incoming` that is still open for `take`, `remove_where` and `any` |
| **Available, before 1.0** | `ordered2` and `compute`: the graph engine, incremental computation, persistent sessions, checkpoints and recovery | They are there to be used. The API can change with a minor release, and the changelog says how. **The format on disk is experimental.** Pin the version |
| **Available, and can change with a minor release** | Everything else: `acyclic`, `attributes`, `compact`, `identity`, the rest of `linked`, `names`, `postings`, `walk`, and also `substitution` | A minor release can change them, and the changelog says how. Pin the version |

**Three things are easily taken for one.** Each stands by itself:

| | Where it stands | Evidence |
|---|---|---|
| **Stability of the format** | Experimental. A later release can write other bytes. A file of another format is refused by name and stays as it is. A repository of v0.4 to v0.8 can be [converted](cli.md#files-of-earlier-versions), its saved sessions cannot | The [bytes are described](ordered2-format.md) and [pinned by a test](../tests/pinned.rs), so they do not change unnoticed |
| **Correctness of the computation** | An answer has to equal a run from nothing, bit for bit. Missing or damaged derived data costs time or is refused, and does not change it | [Random histories](compute.md#evidence) that are compared with a run from nothing, and damaged files. This is evidence and no proof, and all of it comes from this project |
| **Durability** | An acknowledged write survives a killed process. On a loss of power it depends on `Durability`, and that is not shown on a real device. Damage that nobody noticed is [outside the guarantee](ordered2.md#what-is-guaranteed-about-damage), so audit and keep backups. `Repository::recover` helps with some damage and not with all | [Faults at every system call](ordered2.md#what-faults-do), and [a simulated loss of power](releasing.md#the-simulated-loss-of-power) |

A module is settled once its interface has not changed since it was released, and an application has deleted its own version for it and runs on it in production. [A test](../tests/settled.rs) uses every function and type of the settled modules, so breaking one breaks the build.

v0.8 made `holders`, `incident` and `outgoing` private. `linked` has everything of the last two, and `attributes` or `postings` finds who holds a value. See the [API of v0.8](api-0.8.md#everything-around-them).

The visitor is supported. It is not a structure to replace your own with, so it is not in this table.

## How to go about it

1. **Write down the order your structure promises**, and test it, before you replace anything. Order of arrival, slot order and storage order are [different things](architecture.md#five-orders), and results can depend on them.
2. Replace one structure at a time and delete the old one in the same change. Do not keep both.
3. Compare more than results: errors, the order of reads, what is charged to a budget, and the state after an edit was refused.
4. Undo is where structures drift apart. Refuse at every edit and at every limit, and compare everything with the state before.

## Example: QLM

QLM is a language model that works on its own graph. Its main branch of 27 December 2026 builds on v0.7.7. It uses `linked` for its connections, `attributes` for its attributes and who holds them, `undo` for its journal, `chain` for token order, `rows` for numeric features, `postings` as an index, and `acyclic`, `compact`, `names` and `walk`. It does not use `identity` yet.
