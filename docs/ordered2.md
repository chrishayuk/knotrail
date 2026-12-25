# Experimental ordered2 storage

**Prototype. The bytes will change.** Enable the `ordered2` feature to try it. Do not store data that must survive an upgrade. The [ordered1 profile](storage-format.md) remains the supported format, and nothing here changes its bytes, journal or checks.

ordered1 writes the whole graph for every revision. ordered2 writes only the parts that changed and keeps the rest shared between revisions. It adds branches, merges, typed properties and edge identities that survive edits.

## What it must provide

| Requirement | Design | Evidence |
|---|---|---|
| Stable occurrence and edge identity | Every use has its own ID. Its slot is a position, not an identity | Moves and equal siblings keep separate IDs |
| Identity, content and location kept apart | IDs name things, digests name content, segments hold positions | Compaction moves every object and changes no commit |
| Ordered dependencies with repeats | Rows are keyed by owner and slot | The ordered visitor gives the same walks as ordered1 |
| Immutable, independently verifiable segments | One digest covers a directory of object digests | Every changed byte is refused |
| Sharing across revisions | Canonical maps cut into content-addressed chunks | [Measured below](#measurements) |
| Several parents | A commit names up to 16 ordered parents | Merge tests |
| Typed properties | Seven value types with canonical order | Property tests |
| 64-bit addressing | All positions, counts and lengths outside a chunk are u64 | By layout. Largest test is one million nodes |
| Borrowed access | A store attaches borrowed bytes and reads borrow from it | By API. No memory-mapped example yet |
| History and provenance | Each commit records its edits. Each record keeps its origin | `verify_history` replays every commit |
| Deterministic reconstruction and compaction | Equal graphs give equal roots. Equal object sets give equal files | 160 random edit batches equal fresh builds |

## Identities

A **state** is the content of a graph. Two histories that reach the same graph have the same state. A **commit** is a publication of a state, with its parents and recorded changes. The commits still differ.

> Equal current outputs never imply equivalent future computation.

An equal state is therefore not permission to reuse a result, and neither is an equal output. Retain the commit pin with every reference. A consumer decides what else makes a result valid.

## Layout

All numbers are little endian. Digests are SHA-256 over the complete object. Every object starts with `KTR2`, a kind byte and three detail bytes, which are zero except in chunks.

| Kind | Contents after the eight-byte header |
|---|---|
| `T` chunk | u32 entry count, u32 zero, keys, count + 1 u32 value offsets, values. Detail bytes are the map tag, the level and zero |
| `S` state | Four root digests in the order below |
| `C` commit | u64 parent count, parent digests, state digest, changes digest |
| `X` edits | u64 count, then the edits in the order requested |
| `I` import | Root of the source ordered1 snapshot |

| Map | Key words | Value | Role |
|---|---|---|---|
| `N` | occurrence | Declaration | Authoritative |
| `F` | owner, slot | Edge ID, target, weight bits, u32 port, declaration | Authoritative |
| `R` | target, owner, edge | Empty | Derived |
| `E` | edge | Owner | Derived |

A declaration holds a u64 origin, a label and properties in ascending name order. Names carry a u8 length and use the ordered1 identifier syntax, up to 255 bytes. Property types are boolean, i64, u64, finite binary64, text, bytes and an external resource named by digest and length. A declaration is at most 64 KiB. Put larger payloads in external resources. The graph does not hold or check them.

**Chunks.** A chunk ends after a key whose mixed hash has five zero low bits, or at 128 entries. The average is 32 entries. Boundaries depend on keys alone, so changing a value never moves one, and a node with many uses spreads over several chunks. Each parent entry holds a child's last key, digest and leaf count.

**Segments.** A segment starts with `KTSEG002`, an object count, the total length and a zero word. A directory of digest, offset and length follows in digest order. Bodies are padded to eight bytes. The segment pin is the digest of everything before the first body.

## Checks

| Operation | Establishes | Does not establish |
|---|---|---|
| Attach with `Verify::Now` | Every object matches its digest | That the graph is complete |
| Attach with `Verify::OnRead` | The directory matches the pin. Each body is hashed on every read | Anything about bodies not read |
| `Graph::open` | The commit and state decode | That indexes and references are complete |
| `audit` | A complete rebuild gives the same state | That the history is honest |
| `verify_history` | Every ancestor audits and its edits reproduce its state | Who published it |

Obtain commit and segment pins from a trusted place. An imported commit names its source root. Replay cannot check it without that snapshot.

## Edits, branches and merges

A batch of edits is judged by its final state. Every target must exist, and an edge ID cannot move to another owner. A refused batch prepares nothing.

Preparing a commit publishes nothing. The SQLite reference repository stores the new segment and moves a branch in one transaction, only if the branch still points at the commit's first parent.

A merge combines changes by occurrence and by complete ordered row. Two different changes to one row conflict, because the order of its uses matters. A history with several latest common ancestors is refused. **A clean merge is a valid graph, not a valid computation.** The consumer must requalify it.

## Measurements

```sh
cargo run --release --locked --all-features --example evolve -- 100000
```

The [example](../examples/evolve.rs) gives each node two uses with scattered targets, then retargets one use per revision. Figures are medians of three fresh processes on shared macOS arm64 hardware with Rust 1.98. Times are milliseconds.

| | 10,000 nodes | 100,000 nodes | 1,000,000 nodes |
|---|---:|---:|---:|
| ordered1 revision | 12.45 | 122.83 | 1,495.07 |
| **ordered2 revision** | **0.39** | **0.52** | **0.50** |
| ordered1 bytes per revision | 1,961,984 | 19,621,205 | 196,192,938 |
| **ordered2 bytes per revision** | **21,655** | **30,708** | **40,651** |
| ordered1 base bytes | 1,960,076 | 19,600,076 | 196,000,076 |
| ordered2 base bytes | 2,914,704 | 29,169,272 | 291,871,688 |
| ordered1 reopen with structural checks | 4.51 | 45.97 | 536.45 |
| ordered2 reopen, all digests | 2.56 | 22.04 | 218.25 |
| ordered2 reopen, directories only | 0.83 | 9.55 | 97.89 |
| ordered2 audit | 6.80 | 92.84 | 1,579.42 |
| 10,000 scattered walks, ordered1 | 3.76 | 8.61 | 15.01 |
| 10,000 scattered walks, ordered2 | 22.50 | 37.13 | 59.44 |
| 10,000 scattered walks, ordered2 hashing each read | 231.97 | 306.34 | 384.08 |

A revision includes opening the parent, editing, and a durable SQLite commit. Its cost no longer follows graph size. That gain has a price:

- **Scattered walks are 4 to 6 times slower.** ordered1 finds a row with one binary search. ordered2 descends a tree and looks up a digest at each level.
- **The base is about 1.5 times larger**, mostly from the two derived maps and 64-bit keys.
- **Reopening still reads every segment**, because the reference repository loads them all into memory.
- **Compare like with like.** An ordered1 reopen checks the whole structure. The ordered2 equivalent is a full reopen plus an audit, which is slower.

SQLite uses FULL synchronous mode for both. This does not request a full device flush on macOS, so neither result establishes survival of power loss.

## Lessons carried over

These come from the QLM storage experiments (FORMAT-004 to FORMAT-020) and VINDEX3.

- Re-reading the full history on each append was the writer's bottleneck. Check new segments only, and keep a cold audit for damage to old ones.
- The best chunk size depends on the workload. Narrow chunks favour edits. Treat 32 as a starting point.
- Content identity is not publication identity. Equal siblings need an ancestry check.
- Reverse references are derived and never authoritative.
- Runs with equal outputs diverged on the next input. A cache key needs ordered dependencies, evidence, policy and revision. A failed run must leave no cache entry behind.
- On small graphs, reuse could cost more byte work than recomputing. Measure it.
- Refuse unknown content. Keep one authority for meaning, however many physical forms exist.

## Open questions

1. An edge ID must be unused in the parent state. Nothing checks that it was never used earlier in history, so publishers must not recycle IDs.
2. Inserting a use early in a row rewrites every later slot. Long rows may need order keys in place of positions.
3. Publishing a merge does not check that the second parent is stored in the repository.
4. Can a row index bring scattered walks close to ordered1 without giving up sharing?
5. Can the edge map be dropped, or built on demand, to reduce size?

## Before this can replace ordered1

- [ ] An independent reader reproduces pinned fixtures and refusals.
- [ ] Interrupted publication and power loss tests pass on real devices.
- [ ] A memory-mapped store is shown on a graph larger than memory.
- [ ] Chunk size is chosen from edit, walk and size measurements on real QLM graphs.
- [ ] Scattered walks meet a target agreed with consumers.
- [ ] A QLM graph survives import, edits, merge, compaction and historical replay with its behaviour checked.
- [ ] Migration from ordered1 is documented and reversible where the content allows it.
