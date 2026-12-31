# LEARN-CONTEXT-001/1 • Discovering a useful attribute set

MATH-021 research supplier. The [grouping grammar](STRUCTURE.md) and [global invocation mechanism](INVOKE.md) are supplied. The learner receives no indication of which attribute to examine in exhaustive or local mode. No consumer input, word model, general-purpose learner or production change is needed. Observing a perfect partition here does not establish a causal dependency.

## Contract

Run `learn-context PATH`, with a new file path in an existing private directory for each history. Use one JSON request per line. Check `ok` on every reply. The following requests illustrate the schema. Substitute real model pins for PIN, CURRENT and EARLIER.

```json
{"op":"fit","search":"exhaustive","observations":[[{},[2,"a",7],9],[{},[2,"b",7],14],[{"p":"0","q":"0"},[2,"a",3,"b",4],14],[{"p":"1","q":"1"},[2,"a",3,"b",4],20]]}
{"op":"predict","pin":"PIN","queries":[[{"p":"0","q":"1"},[3,"a",5,"b",2]]]}
{"op":"append","pin":"PIN","observations":[[{"p":"0","q":"1"},[2,"a",3,"b",4],14]]}
{"op":"read","pin":"PIN"}
{"op":"withhold","pin":"PIN","query":[{"p":"0","q":"0"},[3,"a",5,"b",2]],"use":5}
{"op":"restore","pin":"CURRENT","from":"EARLIER"}
```

* A compound observation uses one to six opaque string attributes, or an empty context for a constant control. All compound observations and questions share the same attribute names. Values are strings. Empty single-operation contexts are fine. All single-operation cues are global, independent of context. A compound lesson requires resolved single-operation bindings. Expressions contain one through four operations. Supply signed integers for which all candidate trees execute without overflow.
* Fit accepts one of four search policies. The default **exhaustive** tests all subsets including the empty set. A partition qualifies if every observed bucket has at least one compatible law. Retain every qualifying subset with the fewest keys. **Pooled** tests only the empty subset. **Fixed** requires an explicit `"keys":["p","q"]` and tests only that subset. These two controls always use the designated partition, checking the queried bucket itself even when another bucket is inconsistent. **Local** evaluates all subsets and uses all shortest matching buckets with surviving laws for each question. It makes no global partition claim. It may miss a necessary distinction elsewhere.
* Grouping scores and evidence memberships are typed Core records in the same native repository as the invocation decisions. A compound lesson has one occurrence. Each proposed partition points at that same occurrence through a separate ordered use. The investigator scores the distinct candidate trees once per example per pass and reuses those outcomes across projections. On append it rescans cumulative examples. Read verifies scores and ordered supports by rerunning qualification. Prediction routes with persisted scores. No evaluation labels are passed to predict.
* Inspect `hypotheses[].keys`, `consistent`, `selected`, `buckets[].context`, `id`, `support`, `survivors` and the 150-rule `catalog`. The empty projection alone is `[[]]`. No selected subset is `[]`. On a local run selection is only reported on each query. A forced subset can be selected even if inconsistent. All diagnoses assume the declared search family. Ties can reflect missing evidence or true equivalence.
* A query needs agreement on the entire ordered tree across all eligible laws and tied selected projections. Distinct trees abstain even at equal numerical answers. An unseen projection of any globally retained subset causes abstention. Unfamiliar values of ignored fields are allowed. A global exact search with no consistent partition returns inconsistent. A single call only needs the acquired operation. Rows give `selected`, bucket `scopes`, tree count and the original [DERIVE](README.md) call receipts on success. Withhold uses an intermediate edge of that query, leaving the model intact. Historical read, cold append and restoration use the same tip and state rules as STRUCTURE.

## Producer evidence

The public verifier exercises duplicate predictive attributes followed by a distinguishing observation, an unseen projection, rejected stale writes, contradictory labels, independent cold restoration, fixed and pooled controls and single-use withdrawal. With two predictive attributes initially tied, a crossed query abstained. One further label resolved the tie. On a factorial four-attribute panel, the learner identified both required coordinates together from 16 subsets. Neither a fixed singleton nor the pooled control resolved the four questions. The local strategy needed one key in one region and two in another. These are producer controls only.

The separate size smoke test used 80 single lessons, 64 compounds and a 120-question batch with four available attributes. All rows produced answers. No independent correctness or timing claim is made for this smoke test.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo +1.88.0 build --release --locked --offline --bins
python3 -B verify_context.py "$CARGO_TARGET_DIR/release/learn-context" > context.json
python3 -B verify_structure.py "$CARGO_TARGET_DIR/release/learn-structure" > structure.json
python3 -B verify_invoke.py "$CARGO_TARGET_DIR/release/learn-invoke" > invoke.json
python3 -B verify.py "$CARGO_TARGET_DIR/release/learn-derive" > derive.json
```

This is a small exhaustive search over a supplied attribute space. It cannot create a missing field or discover a grouping outside the 150 supplied alternatives. Outcome-dependent selection on this development set needs independent confirmation.
