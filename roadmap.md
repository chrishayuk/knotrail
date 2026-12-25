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
| **v0.1** | Embedded foundation | Released as a source preview |
| **v0.2** | Faster hashing, native Workbench, experimental ordered2 storage and computation | Both crates are on crates.io |
| **v0.3** | Storage qualification and graph evolution | ordered2 passes its [qualification list](docs/ordered2.md#before-this-can-replace-ordered1). ordered1 files still open |
| **v0.4** | Production-quality incremental runtime | The [acceptance test](#v04-acceptance-test) passes under independent review, for more than one consumer on the same engine |
| **v0.5** | [Computational substitution](docs/substitution.md) | A replaced region is accepted only with evidence that covers later edits and observations |
| **v0.6** | Wider queries and graph algorithms | A consumer uses each one that is added |
| **v0.7** | Language bindings | A consumer outside Rust runs the conformance fixture |
| **v0.8** | Performance and hardware acceleration | Report complete costs and numerical contracts at 1, 10 and 100 million nodes |
| **v0.9** | Hardening and compatibility | Exercise upgrades, fault injection and independent readers |
| **v1.0** | Stable engine and storage specification | Publish compatibility commitments backed by conformance fixtures |

QLM integration proceeds alongside these releases.

### Where it stands

| Release | Available as an experimental feature | Still open |
|---|---|---|
| **v0.3** | Everything listed below, with compaction run on request. The acceptance test passes at a million nodes | Power-loss tests, an independent reader and slower reads on some real graphs |
| **v0.4** | Every capability listed below. The acceptance sequence passes on a trained QLM model | Independent review, a stable API, graph changes made by running operations, qualified caches, resource accounting and a second consumer |
| **v0.5** | Branch prototype only. The spreadsheet example tests fixed-boundary substitution, delayed divergence and rollback | Region resizing, shared resource ownership, persistent qualification receipts and independent review |

Experimental means opt-in, with an API and bytes that will change. A release is done only when its own condition is met.

### v0.3 — Graph evolution

Typed node and edge properties, stable edge identities, incremental transactions, branching and merging, structural diffs, reads of any past revision, background compaction, historical provenance, and backup and recovery.

**Acceptance test.** Create a million-node graph and branch it. Change each branch independently, compare them and merge the compatible changes. Reproduce every historical state exactly. Overlapping changes must be refused, and compaction must change no identity.

### v0.4 — Incremental runtime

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

Cache validity must bind ordered inputs, dependency identity, revision and execution contract. Test memory hits and independent disk restoration separately.

### v0.5 — Computational substitution

Select a region, record its external uses, run each revision under identical inputs and retain both observations. The consumer defines equivalence. Require rejection without a head change, stale-writer protection, historical reconstruction and safe resource ownership before retirement. The [experimental implementation](docs/substitution.md) covers fixed boundaries. A native Substitution Inspector and resource retirement remain planned.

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

Distributed execution, replication and vector indexing are not planned for these releases. More import formats wait for a consumer that needs them. Any future server would be an optional consumer of the same embedded API.
