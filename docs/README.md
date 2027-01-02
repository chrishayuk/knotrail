# Knotrail engineering guide

[Knotrail Learn](../crates/knotrail-learn/README.md) · [Consumer qualification and research archive](../experiments/learn/README.md)

[Learn the fundamental operations](operations/README.md) · [Cookbook](cookbook.md) · [Replay in Workbench](../workbench/README.md)

Follow the six-station grid to learn how values change. Use the twelve-node CLI fixture below to practise editing parallel wires.

[Getting started](getting-started.md) · [Native Mac app](../workbench/README.md) · [Roadmap](../roadmap.md) · [Release history](../CHANGELOG.md)

Ordered traversal is supported. The graph engine, incremental computation, persistent sessions, checkpoints and recovery are available, with an API from before 1.0 and an experimental format on disk. For the rest, see [what you can count on](adopting.md#replace-your-own-graph-structures). A stored graph can be part of a larger model. A consumer must supply its operation definitions, admissible edits and continuation contract.

1. [Start with a twelve-node power grid](cli.md). Read, query, revise, audit and recover it from a fresh process. Then [run a graph that waits and changes](cli.md#run-a-graph-that-waits-and-changes).
2. [Embed the graph](architecture.md), or [replace structures that you keep yourself](adopting.md). Connect an application row provider and understand how order, identity and validation interact.
3. [Read the bytes of ordered1](storage-format.md), the format of version 0.8 and before. Only `knotrail-convert` reads them.
4. [Publish a revision](ordered2.md#repository-packs-and-recovery). Know [what each check establishes](ordered2.md#checks) and when a full audit is required.
5. [Plan a structural query](query-planning.md). Inspect bounded paths without changing the computational graph.
6. [Measure costs](performance.md). Separate admission, updates, traversal, waiting and learning from process memory.
7. [Follow the storage design](ordered2.md). Read [every byte of the experimental format](ordered2-format.md), its measurements, how to [carry a history over](ordered2.md#carry-a-history-over) and what remains open.
8. [Run computation over a graph](compute.md). Supply operations, recompute only what changed, let operations wait or edit the graph, resume after a restart and see what the engine has been checked against.
9. [Replace part of a graph](substitution.md). Try a replacement on the same observations, keep the evidence and take it back if it fails later.
10. [Import computations from other formats](importing.md). Know what an imported model can and cannot do.
11. [Publish the crates](releasing.md), and [the Python package](python-packaging.md).
12. [Check compatibility](conformance.md). Exercise refusal, malformed bytes, process interruption, causal edits and rollback.
13. [Read the draft specification](specification.md). See what v1.0 could promise, and which of it is shown today.
14. [Declare what a session needs to be restored](restorable.md). Where each kind of state belongs, and a test that finds what was forgotten.
15. [Read the proposal for the storage of v0.9](storage-0.9.md). One file for graph and session, versions for each contract, and opening without reading everything. It says what was planned, and the documents of each part say what was built.
16. [Use it from Python](python.md). Write arithmetic with operators, run only what changed, correct the past and try alternatives.
17. [Compute a cause yourself](causes.md). Every byte of the digest by which a result is found again, with a fixture and a small reader.
18. [Read a saved session yourself](session-format.md). Every byte of the log and its tables, with a fixture and a small reader.
19. [See where the ten goals stand](acceptance.md). For each, its condition, the evidence, what is missing and who works on it.
20. [See what the format of v0.9 has to achieve](format-0.9-conditions.md). Costs, damage that must be noticed and equivalence with v0.8.0, written before its design was read.
21. [See how other programs will qualify the engine](consumer-qualification.md). Three programs, what each has to show, and where they stand.
22. [Keep a graph in fewer bytes](compact-storage.md). An experiment behind the feature `dense`, what it saves and what it costs.
23. [Read the bytes of the dense form](dense-format.md). An experiment behind the feature `dense`: packs that take less room, with every identity unchanged.

## Design rules

* The graph defines occurrences and their uses. Changing a derived index must never change the set or order of eligible uses.
* Content, computational equivalence and occurrence identity are separate. Equal results can respond differently to later edits.
* Keep numerical order, input domains and provenance explicit. A consumer knows when a result is valid for future work.
* Refuse a missing requirement. Distinguish a present empty row from an unavailable row. A failed traversal supplies no trustworthy partial answer.
* Preserve a single source of graph structure. Neither the viewer nor the inspection plan owns application decisions.
* A storage change earns a compatibility claim only after an independent read, edit and historical replay under the same declared contract.
