# Replace your own graph structures

You can use parts of Knotrail inside an application that keeps its own graph, without storing anything in Knotrail. These modules have no dependencies and need no feature:

```toml
[dependencies]
knotrail = { version = "0.7.8", default-features = false }
```

| You keep | Replace it with | What you still decide |
|---|---|---|
| Neighbours in order, in one array | `OrderedCsr` (supported) | What nodes and edges mean |
| Who refers to a node, in order of arrival | [`incident::Incoming`](architecture.md#uses-in-order-of-arrival) | When a use arrives and leaves |
| Outgoing uses by relationship | [`outgoing::Outgoing`](architecture.md#outgoing-uses-by-relationship) | What counts as a relationship |
| Both of these, kept in step by hand | [`linked::Linked`](architecture.md#both-directions-together) | Everything else that belongs to a node, and the limits |
| Who holds a value | [`holders::Holders`](architecture.md#owners-of-a-value) | The attributes themselves |
| A journal that takes edits back | [`undo::attempt`](architecture.md#edits-in-place-that-can-be-taken-back) | How to undo each kind of edit |
| A log that is run again from the start after a correction | [`replay::Replay`](architecture.md#correct-an-earlier-step) | What a step does, and names that do not depend on other steps |
| A search for everything that some nodes reach | [`walk::walk`](architecture.md#what-some-nodes-reach) | Neighbours, where to stop, and the budget |
| A check that links form one line | [`chain::follow`](architecture.md#one-line-in-the-order-of-its-links) | Which nodes belong to it |
| Numeric features of nodes | [`rows::Rows`](architecture.md#one-row-of-values-per-owner) | Which values are valid |
| Inverted index whose order of values matters | [`postings::Postings`](architecture.md#values-in-order-of-arrival) | Weights, and when a value gives up its place |
| Interned names | [`names::Names`](architecture.md#numbers-for-names) | How wide a stored number is |
| Closing a temporary region | [`compact::keep`](architecture.md#keep-part-of-the-newest-nodes) | What to keep, and moving the data |
| A cycle check before writing | [`acyclic::closes_cycle`](architecture.md#would-a-plan-close-a-cycle) | What a dependency is, and the budget |
| Caches that rest on something absent | [`watch::Watches`, or `watch::Ruled` for many of one kind](architecture.md#what-a-conclusion-rests-on) | What a topic is, and reporting each change. In `compute` the engine [reports them itself](compute.md#conclusions-that-rest-on-absence) |

All but `OrderedCsr` are experimental. How far you can rely on them differs:

| | Modules | What you can count on |
|---|---|---|
| **Settled** | `incident`, `outgoing`, `undo`, `rows`, `chain` | Code that uses them keeps compiling and means the same in every 0.7 release. v0.8 removes what something newer replaces, and says what to use instead. New functions can be added, and are settled only once an application runs on them. For `Incoming` that is still open for `take`, `remove_where` and `any` |
| **Moving** | `acyclic`, `attributes`, `compact`, `holders`, `identity`, `linked`, `names`, `postings`, `replay`, `walk`, `watch` | A minor release can change them, and the changelog says how. Pin the version |

A module is settled once its interface has not changed since it was released, and an application has deleted its own version for it and runs on it. [A test](../tests/settled.rs) uses every function and type of the settled modules, so breaking one breaks the build. `compute`, `ordered2` and `substitution` are moving too.

## How to go about it

1. **Write down the order your structure promises**, and test it, before you replace anything. Order of arrival, slot order and storage order are [different things](architecture.md#five-orders), and results can depend on them.
2. Replace one structure at a time and delete the old one in the same change. Do not keep both.
3. Compare more than results: errors, the order of reads, what is charged to a budget, and the state after an edit was refused.
4. Undo is where structures drift apart. Refuse at every edit and at every limit, and compare everything with the state before.

## Example: QLM

QLM is a language model that works on its own graph. It uses `Incoming` and `Outgoing` and has deleted its own indexes. A trial copy also replaced its attribute index, journal, token order, region closing, cycle check, names and dense rows. All of its 1,850 tests pass on that, with 214 lines fewer. The trial is not adopted.
