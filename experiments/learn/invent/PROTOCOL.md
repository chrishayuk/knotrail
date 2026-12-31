# Local worker contracts

Use disposable paths for newly created native repositories. All workers accept one JSON object per line and return one object with ok. Reject errors before reading results. Rebuild with the following commands at the research archive root.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
export BIN="$CARGO_TARGET_DIR/release"
cargo +1.88.0 build --manifest-path experiments/learn/derive/Cargo.toml --release --offline --locked --bins
cd experiments/learn/invent
python3 -B chain.py "$CARGO_TARGET_DIR/learner"
```

### invent PATH

The complete driver in chain.py uses a new process for each call. The last command above creates a durable three-operation learner. Search returns the next separating pair, the fitting candidate and partial counts, total signatures, operation inventory and term visits. A qualifying commit starts unpromoted. Use null pin and a nonexistent path to begin. No new labels are accepted in prediction. The worker takes a finite pool supplied by the experiment. It has no access to the unseen qualification cases at search time.

```json
{"op":"search","pin":null,"lessons":[[2,2,4],[3,2,6],[4,3,12],[5,4,20]],"pool":[[0,0],[0,1],[1,0],[4,0],[0,4]],"depth":3,"loops":true,"guard":true,"small":false,"commit":false}
{"op":"read","pin":"PIN"}
{"op":"predict","pin":"PIN","id":1,"inputs":[[7,8],[12,9]]}
{"op":"promote","pin":"TIP","id":1,"enabled":true}
```

Append the requested pair and its observed target to the lesson list and resubmit. Use commit true after one total signature remains. Definitions are one-based. Depth limits binary expression nodes to 0–3. Conditional and loop schemas are separate. Guard enables the first-step exception. Small restricts literals to 0 and 1. Prediction returns [result or null, interpreter visits]. null covers unsupported counts, overflow and exhausted fuel. Search receipts are experimental outputs. Typed terms, ordered input edges, lessons and eligibility are in the native graph.

### learn-plan [TRAINING-ARRAY]

One BENCH-060 panel per request, no truth field. Supply integer rows, costs, observations and remaining budget. Zero price means unavailable. At most 64 hypotheses and 256 probes. Optional depth is 1, 2, 3 or "exact". Default 2. Policy is "plan", "greedy", "inherited" or "learned". Default "plan". Fallback is "stop" or "split". Default "stop". Exact search has a 100,000-state limit. Use train array fixtures/planning.json for source policies. Training occurs once per process. Each request recomputes from supplied evidence. The response reports next, reason, survivors, choices, success, cost_sum, states and train_states. The latter is the same training total on each reply. See planning.py for an independent diagnostic and matched source panel checks.

### authority PATH

```json
{"op":"fit","mode":"context","rows":[{"group":"o1","event":"e1","arm":"a","offer":"u","attrs":[0,1],"base":0.5,"permission":"once","pin":"producer","gain":1}]}
{"op":"read","pin":"MODEL"}
{"op":"predict","pin":"MODEL","rows":[{"group":"o2","event":"e2","arm":"a","offer":"v","attrs":[0,1],"base":0.5,"permission":"once","pin":"producer"}]}
```

Use "pooled" for the intercept-only control. Group means independent origin. Events are globally unique contiguous blocks. Each offer identifies one distinct use within an event. Arm identifies a stable computation across examples. Up to 12 fixed-order integer attributes are available before intervention. Permission should identify the continuation schedule. The offer pin is the producer scope. The outer pin is the native authority model revision. Each prediction event contains choice, group_overlap, disagreement and per-projection votes with reasons and estimates [gain, support]. Missing support gives null. Keep the scored outcome table separate from prediction and qualify unchanged behaviour on siblings after withdrawal.
