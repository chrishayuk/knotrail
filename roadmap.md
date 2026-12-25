# Knotrail roadmap

Knotrail remains usable offline as an embedded Rust library. Applications own domain policies. Every new backend or frontend must preserve the same ordered uses, refusals and provenance. These are engineering priorities without promised release dates.

## Available in v0.1.0

The [first preview](CHANGELOG.md) covers resident traversal, immutable snapshots, a linear SQLite journal, bounded read-only queries, a CLI and a native Mac Workbench. The [conformance suite](docs/conformance.md) defines the tested scope.

## Next milestones

| Priority | Work | Acceptance test |
|---|---|---|
| 1. Consumer integration | Replace a consumer's private expansion loop with the public visitor | Compare ordered witnesses, score bits, cancellation and refusal points on both sides. Keep policy in the consumer |
| 2. Recovery | Document backup and restore from a pinned head | Interrupt publication, damage an older revision and verify a fresh reader detects an incomplete chain |
| 3. Larger graphs | Bound the cost of edits and inspection | Compare changed bytes, admission time, peak memory and complete request latency with the [full snapshot baseline](docs/performance.md) |
| 4. Workbench | Load a bounded neighbourhood on demand | Keep stable selection across revisions and refuse incomplete views explicitly |
| 5. Interchange | Qualify an independent snapshot reader | Reproduce fixture bytes, parallel slots, signed zero, predecessor identity and malformed-input refusals before stabilising the layout |

## Research

Incremental compaction, branches, alternative transactional stores and additional query languages need independent equivalence tests. Distributed execution remains exploratory. Any future server would consume the same embedded API. A language model runtime, training system and remote service are outside the current release.
