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

A version such as v0.3.0 opens a line of work. The milestone is reached only when its condition is met.

| Release | Focus | Done when |
|---|---|---|
| **v0.1** | Embedded foundation | Released as a source preview |
| **v0.2** | Faster hashing, native Workbench, experimental ordered2 storage and computation | Both crates are on crates.io |
| **v0.3** | Storage qualification and graph evolution | ordered2 passes its [qualification list](docs/ordered2.md#before-this-can-replace-ordered1). ordered1 files still open |
| **v0.4** | Production-quality incremental runtime | The [acceptance test](#v04-acceptance-test) passes under independent review, for more than one consumer on the same engine |
| **v0.5** | Computational substitution | A replaced region is accepted only with evidence that covers later edits and observations |
| **v0.6** | Wider queries and graph algorithms | A consumer uses each one that is added |
| **v0.7** | Language bindings | A consumer outside Rust runs the conformance fixture |

QLM integration proceeds alongside these releases.

### Where it stands

| Release | Available as an experimental feature | Still open |
|---|---|---|
| **v0.3** | Everything listed below, with compaction run on request. The acceptance test passes at a million nodes | Power-loss tests, an independent reader and slower reads on some real graphs |
| **v0.4** | Every capability listed below. Evolution and deferral came with v0.3.0. The acceptance sequence passes on a trained QLM model | Independent review, a stable API, learning on a trained model, qualified caches, resource accounting and a second consumer |
| **v0.5** | Nothing in this release | Design and qualification |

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
| Evolution | Let operations edit the graph that later ticks run on |
| Deferral | Keep an operation pending until what it needs arrives, then complete it and everything that waited for it |

The [acceptance test](#v04-acceptance-test) uses a real QLM graph. QLM and Glimmer supply the operations.

### Deferral

ABSYS, Q-systems, Oz and concurrent constraint languages could suspend a computation, keep rival readings and resume when information arrived. A consumer should not have to build that again. Knotrail keeps what is pending, why, and what it wakes. The consumer decides what missing evidence means, which reading is right and when to commit.

| Step | Subject | State |
|---|---|---|
| DEFER-001 | Pending as a first-class result | Prototype |
| DEFER-002 | Wake-up when a dependency changes | Prototype |
| DEFER-003 | Cascading wake-up without further input | Prototype |
| DEFER-004 | Waiting across a restart | Prototype |
| DEFER-005 | Missing and barring dependencies | Prototype for an operation's own row |
| DEFER-006 | Rival alternatives and independent witnesses | Prototype. Equal alternatives do not share runs |
| DEFER-007 | Cycles and quiescence | Open. A cycle without a delay is refused |
| DEFER-008 | Correction and retraction | Prototype |
| DEFER-009 | Cancellation and resource accounting | A refused call leaves no trace. Accounting is open |
| DEFER-010 | Independent QLM qualification, then retiring its duplicate | Open |

QLM already has its own waiting requests, wake-ups and incoming indexes. Its [migration register](https://github.com/chrishayuk/qlm/blob/main/docs/architecture/knotrail.md) says what must be shown before they can go. Compared on 25 December 2026:

| QLM needs | Knotrail today |
|---|---|
| One change wakes a chain of requests, without polling or new input | Available. Not yet run on QLM's own requests |
| The same wake-ups after a restart, and none for an unchanged revision | Available |
| A dependency on something absent | Within an operation's own row. A new match elsewhere needs a use that reads it |
| One budget for a whole wake-up, checked before every read | Open. Only the number of operations is bounded |
| A caller that can cancel between reads | Open. Only an operation can end a pass |
| Incoming uses in the order they were added, by type and bounded | Open. ordered2 returns them by owner |
| Independent witnesses for one shared result | Available through a shared occurrence |

The budget and cancellation belong to DEFER-009, which comes next.

Every step needs an example that has nothing to do with language models. Shared partial information, where several constraints narrow one value, is not planned as a separate mechanism yet. A consumer can represent it as values.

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
