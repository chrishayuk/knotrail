# LEARN-INVOKE-001/1 · learning an arithmetic invocation

Experimental MATH-018 supplier. A cue is an opaque string, even if it happens to name an operation. Fit accepts only observations and an optional restriction on operand order. Prediction accepts only a model commit and unlabelled queries. All arithmetic is signed checked i64. The independent Maths evaluation uses the public worker.

## Supplied and acquired

The experiment supplies three primitives, two possible bindings of two operand positions, a binary frame, strict agreement with observations and a left-associated two-call frame. The learner acquires a primitive and its binding for each cue independently. There is no reverse-subtraction primitive. Both orders can use the same subtraction implementation. Nothing in this study learns how to group a string, invent an arithmetic primitive, determine reduction order or emit a word.

For each observation the native training graph contains two literal inputs and one literal target, with separate occurrence IDs. Each candidate consumes the two inputs by ordered uses. A score node reads its candidate outputs and targets in observation order. A decision node reads the scores. Every candidate must explain every observation of its cue to remain eligible. No support threshold beyond one observation is imposed. Scores and the decision are computed by Core operations. An exact tie between the two orders of addition or multiplication is a single hypothesis by commutativity. Written order is the canonical representative. Numeric evidence cannot identify orientation for those operations. Other ties stay unresolved. Independent cues need not acquire different meanings.

Fit executes a provisional graph, records each choice on its decision node, then checks the published candidate against a fresh Core execution before publication. Read reopens the exact commit with Learn 0.1.0 and re-executes the decision graph. Append adds new observations and extends affected score rows without replacing existing uses. It re-evaluates the accumulated evidence. The procedure does not implement a learned search priority or claim cheaper fitting. All persistent state lives in Core 0.10.2.

Prediction reads frozen decisions. It does not fit on the query or take a target, hint, supplied mapping or intermediate result. For each resolved query the worker instantiates a temporary native execution graph with the model pin and decision IDs attached to the operations. The [DERIVE-001 executor](README.md) runs that graph and checks the actual reads against Core's dependency basis. The only arithmetic kernel is shared by training and execution. A query graph is reproducible from its model and prompt. Only model revisions are persisted in the repository.

## Reproduce

From this directory with the locked dependencies cached, run the following.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --locked --offline --bins
worker="$CARGO_TARGET_DIR/release/learn-invoke"
python3 -B verify_invoke.py "$worker" > invoke.json
python3 -B verify.py "$CARGO_TARGET_DIR/release/learn-derive" > derive.json
db="$(mktemp -d)/graph"
echo '{"op":"fit","observations":[[2,"u",7,5],[2,"v",7,14]]}' | "$worker" "$db"
```

## Public contract

Run `learn-invoke PATH` with one JSON object per input line. The worker returns one JSON object per line. The parent directory must already exist. Fit requires a new path. Preserve the entire repository directory. Use a new path for each independent history. Check the `ok` field on every response. The following examples replace PIN with the exact lowercase model commit returned by fit.

```json
{"op":"fit","observations":[[2,"u",7,5],[2,"v",7,14]],"fixed_order":false}
{"op":"read","pin":"PIN"}
{"op":"predict","pin":"PIN","queries":[[4,"u",9],[4,"u",9,"v",3]]}
{"op":"append","pin":"PIN","observations":[[8,"u",11,3]]}
```

* **Fit** takes nonempty observations of the form `[x,cue,y,target]`. Use `fixed_order:true` to allow written order only. This setting is retained across appends. Missing or malformed arguments, empty training cues, unknown fields and numeric overflow refuse the request. Overflow in any investigated candidate refuses the whole fit or append.
* **Read and append** return the same schema as fit. `pin` names the commit, `state` names graph content and `parents` links the revision. An append must name the current tip. Historical commits remain readable. Each decision reports cue, stable ID, exact counts per offered binding, target occurrence IDs in support order, Core provenance and an accepted binding or null. Reasons are `accepted`, `ambiguous` and `inconsistent`. Contradictions are retained as evidence and can revoke a previous choice.
* **Predict** returns one row per query. Status `unknown` means a cue was never observed. Status `unresolved` means no unique rule was admitted. Both return null with no partial answer. The worker does not project an operand or substitute another computation. Execution overflow refuses the batch.
* A successful prediction supplies signed `value`, final `result`, ordered `bindings` and `execution.calls`. Model decision IDs and execution call IDs occupy separate scopes. Local literals use IDs 1, 3 and optionally 5. Call 2 acts on the first frame. In a longer query call 4 receives the produced result of call 2 and the final literal. Binding order indexes each local three-position frame including its cue. Thus a second binding of `[2,0]` reads source IDs `[5,2]`. Verify the earlier result ID inside the later actual input, including provenance and use identity. Top-level pin is the persistent model. The nested execution pin describes the temporary query graph.

## Producer checks

The public verifier builds two independent copies of the same histories and compares complete reports across fresh worker processes. It checks opposite cue meanings, three primitive choices, both subtraction orders, signed results, fixed-order refusal of reverse subtraction, ambiguous and unseen cases, requalification after append, contradiction, cold reads, stale mutation, failed overflow, rejection of target-bearing queries and exact result references in both operand positions. A fresh fit to the ordered concatenation must match appended state and decisions. The model pins differ because the parent histories differ.

With two and seven mapped to five, the worker admitted subtraction in swapped order. Four and nine then yielded five. The next call consumed that result and multiplied it by three, yielding fifteen. In a separate case the first call added six and eight. The second call consumed fourteen on its right and produced three minus fourteen, or negative eleven. The fixed-order model abstained on both chains.

These are small producer controls. Independent generalisation, shortcuts and cross-consumer qualification are separate assessments. Neither this worker nor the arithmetic policy is part of a Learn release.
