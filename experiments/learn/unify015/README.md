# LEARN-UNIFY-015/1 · Nested binding from opaque rows

Research only. Use trusted disposable INVENT-001 graphs. No production changes or authority. [Rust worker](../derive/src/bin/bindings.rs) · [Development check](check.py) · [Reference results](expected.json)

The learner sees rows of signed i64 values, one target per row, an external vocabulary of IDs promoted in a pinned INVENT-001 graph and two bounds on construction. It receives no operand pairing, semantic label, constant or supplied projection. It can choose any input position at any leaf, including repeated uses. Row order matters for charged early exits. The caller supplies equal-width, already encoded rows. There is no acquisition of segmentation, reference roles, causal independence, the primitive vocabulary or the search bound.

## Local contract

Run `bindings INVENT_DB MODEL_DB`. Each stdin line contains one object. Each output is one JSON object. Check ok before consuming results. Use a fresh path for the second database on fit. Source is the current invent branch head. IDs start at one. Expressions are either zero-based input indices or ordered [definition,left,right] triples. Roots are local native occurrence IDs in the same order. Example for the supplied three-definition development graph with a promoted first definition follows.

```json
{"op":"fit","source":"INVENT_TIP","ids":[1],"depth":2,"calls":3,"lessons":[[[2,3],6],[[3,4],12]],"limit":2000000}
{"op":"read","pin":"MODEL_PIN"}
{"op":"predict","pin":"MODEL_PIN","rows":[[0,2],[2,129],[5,9]]}
{"op":"predict","pin":"MODEL_PIN","rows":[[5,9]],"cut":1}
```

* Depth counts calls along the longest path, 1–3. Calls bounds all call occurrences, 1–7. Every root has at least one call. Width 1–16, rows 1–512. Up to 32 different promoted definitions. Direct bindings only to eligible IDs. Their historical dependencies can remain executable after promotion changes. Acquisition checks the current source revision and prediction rejects a changed source, even if a later edit restores a prior body.
* The worker tries every syntactic tree permitted by both bounds in increasing call count, all splits, ordered definitions and operand assignments. It short-circuits a candidate on the first failure or mismatch. It keeps all exact trees, including equal-valued explanations with different references. A bounded search is complete only within its supplied grammar. Exhaustion at the requested trial limit (1–10,000,000), more than 8,192 matches or the visit guard returns ok false and publishes no fit. Each fit or prediction pass checks 200 million interpreter visits after each expression-row evaluation, allowing at most seven calls of overshoot. A complete search with no fit is a valid empty model.
* The original INVENT-001 evaluator runs every call with fresh 100,000-visit fuel, checked arithmetic and its 128 repetition bound. A refused inner result short-circuits the outer call. A decision requires every alternative to produce the same defined value. Numeric zero counts as a result. Reasons are agree, no_fit, refusal and disagree. Conflicting defined results take precedence over a concurrent refusal. The witness lists up to two distinct results with their first model roots and the first refusing root if present. Optional cut interrupts a source definition after intact producer and evidence replay. It changes no stored graph.
* Native Core edges reference every ordered operand, source program ID, exact producer revision, observation field, target and retained alternative. Fit and read expose the same pin, expressions, roots and counts. The model pin binds the evidence. No origin metadata beyond ordered cases is inferred. The worker reopens and rechecks each exact match against every stored lesson before prediction. It trusts the original exhaustive fit for completeness. It does not rerun search on prediction. Grants for deployment and promotion are disabled. Use separate single-writer lab copies. The head checks across stores do not provide atomic publication.
* Work counts candidate trials, expression-row evaluations, actual INVENT invocations, interpreter node visits and refused invocations. Prediction trials remain zero. The recheck field accounts separately for model lesson replay. Producer lesson count is reported. Producer compilation and its own requalification, graph reads, writes, enumeration overhead and I/O lie outside these visit counts. No cost saving or general transfer claim.

## Development evidence

The original frozen INVENT binary acquired binary equality on sixteen examples. From all 81 ordered ternary four-input rows labelled by equality of two equality outcomes, depth one produced no fit at 16 trials. Depth two found eight at 400 trials. Depth three found exactly those eight at 1,424 trials with a three-call bound. A separate Python enumerator checked every tree. All 256 unseen rows at each successful depth agreed with the reference. The held values were −11, 4, 23 and 42. The supplied target pairing was used only in the scorer. These are generated development cases, not the separate Maths qualification.

A cut to multiplication inside a power definition preserved the zero-exponent result and refused the positive exponent. Restoration returned both answers. Other controls cover contradictory labels, ties, partial refusal, ambiguity across two programs, stale and unpromoted definitions, limits, full depth-three trees and 512 rows of width 16. No held Maths inputs were used.

## Rebuild and check

From this directory, with the offline lock and the original LEARN-INVENT-001 archive in its usual location (or set A), run the commands below. The consumer should make its own source copy.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --offline --locked --manifest-path ../derive/Cargo.toml --bin bindings
export WORKER="$CARGO_TARGET_DIR/release/bindings"
python3 -B check.py > "$CARGO_TARGET_DIR/actual.json"
cmp expected.json "$CARGO_TARGET_DIR/actual.json"
```

Frozen macOS arm64 worker SHA256 `e2afd3977930208ec4dd94a42a0443dfc8836d26fada2762ab982245cb46faf1`.
