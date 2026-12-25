# Knotrail roadmap

**A persistent, versioned computational graph engine.** It is embedded, works offline and knows nothing about any particular model. These are engineering priorities without promised dates.

## Who owns what

Knotrail runs the graph. Consumers say what it means.

| Knotrail | Consumers |
|---|---|
| Graph representation | Domain semantics |
| Persistent storage | Model architecture |
| Execution scheduling | Operation implementations |
| Dependency tracking | Mathematical operators |
| Cache management | Cache validity requirements |
| Invalidation propagation | Domain-specific dependencies |
| Revision management | Learning and acquisition |
| Execution tracing | Interpretation of results |

An operation is supplied by the consumer and called by Knotrail. The library never contains a tensor kernel, a model format or a learning rule. QLM, Glimmer and unrelated applications use the same infrastructure.

**Equal current outputs never imply equivalent future computation.** Every release must hold to this. Knotrail reuses a result only when the consumer's validity requirements are met.

## Releases

| Release | Focus | Done when |
|---|---|---|
| **v0.1** | Faster hashing, crate publication, QLM integration | Both crates are published. QLM main expands its graph through the public visitor with matching witnesses, score bits and refusals |
| **v0.2** | Native Workbench, ordered2 specification and prototype | Workbench loads a bounded neighbourhood on demand. The [ordered2 design](docs/ordered2.md) is reviewed against real QLM graphs |
| **v0.3** | Properties, incremental commits, branching, diffs | ordered2 passes its [qualification list](docs/ordered2.md#before-this-can-replace-ordered1). ordered1 files still open |
| **v0.4** | Execution, scheduling, invalidation, caching, tracing | The acceptance test below passes |
| **v0.5** | Real-world qualification, performance, scaling | Reproducible results at 1, 10 and 100 million nodes, with memory and recovery measured |

[v0.1.0](CHANGELOG.md) is available as an engineering preview. Faster hashing, publication and QLM integration follow in the 0.1 series.

### Where it stands

| Release | Available as an experimental feature | Still open |
|---|---|---|
| **v0.2** | Native Workbench. ordered2 design, prototype and measurements | Bounded loading in Workbench. Review of ordered2 |
| **v0.3** | Everything listed below, with compaction run on request. The acceptance test passes at a million nodes | Power-loss tests, an independent reader and slower reads on some real graphs |
| **v0.4** | Every capability listed below. The acceptance sequence passes on a trained QLM model | An independent review, a stable API and Glimmer on the same engine |

Experimental means opt-in, with an API and bytes that will change. A release is done only when its own condition is met.

### v0.3 — Graph evolution

Typed node and edge properties, stable edge identities, incremental transactions, branching and merging, structural diffs, reads of any past revision, background compaction, historical provenance, and backup and recovery.

**Acceptance test.** Create a million-node graph and branch it. Change each branch independently, compare them and merge the compatible changes. Reproduce every historical state exactly. Overlapping changes must be refused, and compaction must change no identity.

### v0.4 — Computational graph engine

| Capability | Purpose |
|---|---|
| Executable operations | Run computation supplied by the consumer |
| Dependency tracking | Know what depends on what |
| Invalidation | Identify affected results |
| Incremental execution | Recompute only affected operations |
| Memoisation | Reuse valid results |
| Lazy evaluation | Compute on demand |
| Scheduling | Run independent work concurrently |
| Deterministic replay | Reproduce previous calculations |
| Execution tracing | Explain how results were produced |
| Intervention | Modify intermediate computation |

The [acceptance test](#v04-acceptance-test) uses a real QLM graph. QLM and Glimmer supply the operations.

## Throughout

Two obligations apply throughout. Backup and restore from a pinned head must detect an incomplete chain after interruption or damage. An independent reader must reproduce the fixtures before any layout is called stable.

## v0.4 acceptance test

Use a real QLM graph and QLM's own operations.

1. **Run** the graph and retain its results, dependencies and trace.
2. **Intervene.** Change one weight in a new revision.
3. **Recompute** only what depends on the change. The trace must name each operation that ran, each that was reused and why reuse was valid.
4. **Compare** with a cold reconstruction from storage in a fresh process. Every declared result must match bit for bit.
5. **Continue.** Apply further edits and new observations to both. They must still match bit for bit after every step, including results, pending work and refusals.
6. **Return** to the original revision and reproduce its original results.

Step 5 decides the test. A warm engine can match once while holding stale state that only shows on the next input. The sequence must therefore include:

- an edit that leaves the current output unchanged and alters a later one
- an edit to one of two identical connections
- an observation that makes a previously ineligible use eligible
- a failed or cancelled run, followed by a successful one

Also report operations, bytes read and time against the cold run. Reuse that costs more than recomputing is a valid finding and must be shown.

## Deferred

Distributed execution, replication and vector indexing are not planned for these releases. Language bindings, more import formats, wider Cypher support and graph algorithms wait for a consumer that needs them. Any future server would be an optional consumer of the same embedded API.
