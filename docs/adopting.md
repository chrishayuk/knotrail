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
| **Experimental** | Everything else: `acyclic`, `attributes`, `compact`, `identity`, the rest of `linked`, `names`, `postings`, `walk`, and also `compute`, `ordered2` and `substitution` | A minor release can change them, and the changelog says how. Pin the version |

A module is settled once its interface has not changed since it was released, and an application has deleted its own version for it and runs on it in production. [A test](../tests/settled.rs) uses every function and type of the settled modules, so breaking one breaks the build.

v0.8 made `holders`, `incident` and `outgoing` private. `linked` has everything of the last two. Where `Holders` stood beside your own values, use [`postings::Postings`](architecture.md#values-in-order-of-arrival) with the pair of attribute and value as its value, and `remove_and_release` in place of `remove`. A question then needs an owned pair, and two indexes cannot be compared with `==`. [`Attributes`](architecture.md#attributes-and-who-holds-a-value) replaces it where the owners are nodes that it numbers, with one value for each attribute. See the [API of v0.8](api-0.8.md#everything-around-them).

The visitor and the [ordered1 format](storage-format.md) with its journal are supported. They are not structures to replace your own with, so they are not in this table.

## How to go about it

1. **Write down the order your structure promises**, and test it, before you replace anything. Order of arrival, slot order and storage order are [different things](architecture.md#five-orders), and results can depend on them.
2. Replace one structure at a time and delete the old one in the same change. Do not keep both.
3. Compare more than results: errors, the order of reads, what is charged to a budget, and the state after an edit was refused.
4. Undo is where structures drift apart. Refuse at every edit and at every limit, and compare everything with the state before.

## Example: QLM

QLM is a language model that works on its own graph. Its main branch of 27 December 2026 builds on v0.7.7. It uses `linked` for its connections, `attributes` for its attributes and who holds them, `undo` for its journal, `chain` for token order, `rows` for numeric features, `postings` as an index, and `acyclic`, `compact`, `names` and `walk`. It does not use `identity` yet.
