# LEARN-STRUCTURE-001/1 · grouping under contradictory evidence

Experimental public worker for MATH-019 and MATH-020. Operands are signed integers. Contexts and cues are opaque strings. All training inputs are labelled examples. All prediction inputs omit the answer and every grouping or operator hint.

## Supplied and acquired

* Single-call lessons share one vocabulary across contexts. The [INVOKE](INVOKE.md) procedure acquires an operation and operand order from them. Supplied primitives are checked i64 addition, subtraction and multiplication. Swapped subtraction uses the same subtraction primitive. Single-call lessons must resolve every cue used in a compound training example. If that precondition fails the proposed revision is refused.
* The grammar supplies all 75 weak priority orders over the four identifiable invocation classes, each with either left or right association at equal priority. That gives 150 candidate rules. The columns are addition, subtraction in written order, subtraction with swapped operands and multiplication. Larger ranks bind earlier. The common tie direction applies at every level. The grammar cannot express arbitrary context-sensitive parses, distinct precedences for aliases of the same learned operation, or different tie directions at different levels.
* Each surviving rule must reproduce every scalar label in its assessment scope. The worker builds each distinct ordered computation once per compound lesson and executes it through the [DERIVE](README.md) kernel. Laws producing the same graph share that evaluation. Each compound observation is retained in a typed Core record, with ordered edges to its operand-binding decisions. Scope records store per-law correct counts and ordered evidence edges. The invocation, evidence and qualification records share one immutable native graph.
* The worker qualifies a pooled scope and one scope per observed compound context. In auto mode it uses the pooled survivors while any remain. It switches to the local scopes only after pooled failure with at least two compound contexts. A local contradiction can leave that scope with zero survivors while preserving another. The split criterion is supplied. The experience determines whether it fires. This tests a specified contextual dependency and cannot infer whether an unexplained conflict was noise or change over time.
* Prediction tests structural agreement for the query. Surviving laws can disagree in general and agree on its entire ordered tree. Only a unique tree is executable. Multiple trees with the same numerical result still cause abstention. No evaluation target participates in this decision. A single operation needs no grouping law.

## Public JSONL contract

Use a private new repository path for each independent history. Fit requires the path to be absent and its parent directory to exist. Run `learn-structure PATH`. Send one request per line. Each line produces one JSON response. Check `ok` before using the result. Replace PIN, CURRENT and EARLIER below with the exact commit pins returned by the worker.

```json
{"op":"fit","context_mode":"auto","observations":[["lesson",[2,"a",7],9],["lesson",[2,"b",7],14],["x",[2,"a",3,"b",4],14],["y",[2,"a",3,"b",4],20]]}
{"op":"read","pin":"PIN"}
{"op":"predict","pin":"PIN","queries":[["x",[3,"a",5,"b",2]],["y",[3,"a",5,"b",2]]]}
{"op":"withhold","pin":"PIN","query":["x",[3,"a",5,"b",2]],"use":5}
{"op":"append","pin":"PIN","observations":[["x",[2,"a",3,"b",4],20]]}
{"op":"restore","pin":"CURRENT","from":"EARLIER"}
```

* An expression contains 1–4 binary operations and alternates integer operands and nonempty string cues. Inputs must fit i64. Overflow at any evaluated step refuses the request. Use small operands for which every competing tree can be evaluated safely.
* Fit options are `auto` (default), `pooled` and `separate`. Pooled always uses the global scope. Separate always requires a matching local scope. Before an automatic split the pooled policy can transfer to an unseen context. After splitting it abstains there. Single-call queries are always global.
* Fit, read, append and restore return the decision report. `catalog` gives the 150 rules with zero-based IDs, priorities and tie direction. For each entry in `scopes`, `context:null` means pooled. `exact[id]` counts matched examples, `support` lists the evidence node IDs, `survivors` lists rules with full agreement and `active` denotes the chosen scope family. An empty evidence set leaves every rule eligible. `split` means local routing is in effect. Check individual survivors before inferring success. `decisions` describes the global single-operation vocabulary.
* Each successful prediction returns the model pin and ordered rows. For resolved rows inspect `scope`, `root`, `bindings`, `execution.calls`, `result` and `value`. Occurrence IDs are one-based positions in the original expression. Odd IDs denote literals and even IDs denote the learned calls. The root can be any call. Within a call, `inputs[slot].use` is the direct use ID. Resolve each actual input result to its source occurrence within this graph. The execution pin describes the temporary query graph. A scope ID of 0 denotes a single operation. Unresolved statuses include `unknown_context`, `unresolved_binding`, `inconsistent` and `ambiguous`. Every such row has a null value.
* Withhold accepts the original pinned query and one intermediate use ID from a successful receipt. It blocks that edge via Core selection in a fresh execution graph. The root becomes missing. Literal uses and nonexistent or unresolved interventions are refused. Repeating the original prediction is the control. This is an ephemeral intervention and never edits training evidence.
* Append and restore require the current tip. Append requalifies the cumulative evidence, including prior compound examples. Restore makes a new commit with the exact previous graph state. Read reopens an immutable revision through Learn, re-executes invocation qualification and verifies grouping scores and ordered support against the stored observations. Prediction uses recorded decisions and scores. A fresh fit and an append can share a state while their different revision pins give different execution identities.

## Reproduce producer controls

From this directory, using a locked offline Rust 1.88 installation and cached dependencies, run the following.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --offline --locked --bins
python3 -B verify_structure.py "$CARGO_TARGET_DIR/release/learn-structure" > structure.json
python3 -B verify_invoke.py "$CARGO_TARGET_DIR/release/learn-invoke" > invoke.json
python3 -B verify.py "$CARGO_TARGET_DIR/release/learn-derive" > derive.json
```

Two independently built local histories produced identical reports through public, cold-process requests. One context initially admitted 62 rules. Opposed precedence examples and subtraction association lessons eliminated all pooled candidates and left 31 per context. A contradictory label in one context left zero there and preserved 31 in the other. Both restores recovered the expected state, including a rewind before any compound lessons. The verifier also checks a numerical tie with differing trees, unseen contexts, withheld intermediate uses, both forced control modes, reversed precedence on three- and four-call queries, stale edits and fresh-versus-appended parity. These are producer checks. The independent consumer evaluation is separate.
