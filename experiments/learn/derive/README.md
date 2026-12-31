# LEARN-DERIVE-001/1 · distinct results and their uses

This isolated, non-publishable MATH-017 supplier takes a declared computation and emits the complete execution receipt. **Operations and operand bindings are supplied.** There is no learned operation choice, numeric parsing, language model, word emission, or claim about arithmetic generalisation.

Knotrail Core 0.10.2 owns the ordered graph, stored revisions, scheduling, operand delivery, incremental revision, causes and provenance. Learn 0.1.0 reopens exact commits. The experimental binary supplies checked signed 64-bit add, subtract and multiply via Core's Operations trait. Its trace records actual invocations. No separate graph, result cache or persistence format is used. Result names are protocol references scoped to one tick of one immutable graph under the reported implementation.

## Public worker

Build offline with cached locked dependencies. The executable takes one native repository path in an existing directory. Choose a new path per history. Keep the entire directory together. Only use disposable repositories made by this worker.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --locked --offline
worker="$CARGO_TARGET_DIR/release/learn-derive"
python3 -B verify.py "$worker" > receipts.json
db="$(mktemp -d)/graph"
echo '{"op":"create","nodes":[{"id":1,"value":2},{"id":2,"value":3},{"id":3,"op":"add","inputs":[1,2]}]}' | "$worker" "$db"
```

Each input line is one JSON request and gets one JSON reply. Check `ok` on each reply. A refused request reports `ok:false` and an error. Send only the supplied operands and operation names. Expected answers stay outside the worker.

* `create` takes distinct positive occurrence IDs. Use small integers as in the example. Each operation takes exactly two ordered input occurrences. Names are `add`, `sub`, `mul`. Signed subtraction is left minus right. Cycles, missing sources and arithmetic overflow fail before publication.
* `{"op":"read","pin":"COMMIT"}` opens that exact commit through Learn and executes all occurrences. An historical read leaves the tip unchanged.
* `{"op":"edit","pin":"TIP","changes":[{"literal":2,"value":4}]}` changes one or more distinct records atomically. The parent must be the current tip. A stale mutation is refused.
* `{"use":6,"source":2}` changes the producer targeted by one input. `{"use":6,"enabled":false}` blocks that input through Core selection. `{"producer":3,"enabled":false}` disables the entire operation. Use these objects inside the changes array. One change per use or occurrence. Disabled producers still receive their operands and run the authority check, yielding no numeric result. There is no substitute for an unavailable value.
* `{"op":"restore","pin":"TIP","from":"OLDER"}` restores node declarations and ordered uses from a previous commit in this repository. It checks exact Core state identity before publishing a new commit. Empty state changes are refused. To run independent forks, repeat create on separate paths with identical input.

## Reading the evidence

Each successful receipt contains `pin`, `parents`, `state`, `implementation`, `calls` and `revision_trace`. Every call in the cold execution carries its stable occurrence ID, definition, revision-scoped invocation, status, enabled flag, result reference, value, scalar content digest, cause and provenance. A missing or withdrawn answer has no numeric result reference. A result is identified by the commit, tick 0, producing occurrence and single output. It is reproducible across processes. It is not a memory address or an execution nonce.

The producer records input histories and values during Core execution and checks them against Session::basis and the supplying session's provenance. In each input the `slot` is the consuming argument index, zero or one. The stable edge ID `use` is twice the consumer ID plus the slot. The output `port` is zero for these one-output operations. `source` names the declared occurrence even for a blocked use. A blocked use has no supplied provenance, value or result reference. An active edge from an unavailable producer has provenance but no numeric result. Compare the two consumers' input result IDs against the one producer result within a receipt. Equal scalar content need not imply equal provenance.

For every non-root revision the worker separately executes the parent, clears its invocation log and calls Session::revise. Its `revision_trace.events` contains each Core outcome and the actual ordered `reread_uses` with supplied histories, null when the operation did not run. The worker checks incremental values, causes and provenance against the cold execution before accepting. These are actual reruns, not an estimate of a theoretical invalidation closure. Reopening reconstructs both executions from stored graph revisions. Session caches are never persisted.

## Producer regression

Two independent repositories produced identical receipts in fresh processes. Each run retained 18 evidence rows including eight restores. The initial graph contained a literal five, two separately produced fives, two consumers of A and one of B. These were the principal intervention outcomes.

| Intervention | A | B | Literal | A + 2 | A × 3 | B − 1 | Incremental calls |
|---|---:|---:|---:|---:|---:|---:|---|
| Baseline | 5 | 5 | 5 | 7 | 15 | 4 | All 15 |
| A becomes 2 + 4 | 6 | 5 | 5 | 8 | 18 | 4 | Changed literal, A, U, V |
| A becomes a fresh 1 + 4 | 5 | 5 | 5 | 7 | 15 | 4 | A, U, V |
| Withdraw use from A to U | 5 | 5 | 5 | Missing | 15 | 4 | U |
| Withdraw A | Missing | 5 | 5 | Missing | Missing | 4 | A, U, V |
| Reverse W operands | 5 | 5 | 5 | 7 | 15 | −4 | W |

The public verifier also checks swapped equal-sum operands, independent literal and B changes, stale writes, unknown pins, refused edits, full cold reads and exact semantic restoration. Compare restored state, cause, provenance, ordered inputs and content after accounting for the new revision prefix in invocation and result IDs. The revision trace always refers to the immediate parent. This is producer-side development evidence. Independent Maths qualification is separate.
