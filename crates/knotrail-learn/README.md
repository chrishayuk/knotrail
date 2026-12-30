# Knotrail Learn

An experimental Rust library for comparing how two systems learn from the same evidence. Version 0.1.0 targets Knotrail 0.10.2 through its public ordered graph API. Core has no dependency on Learn. This crate has its own manifest, lockfile and release cycle.

## Run a controlled experiment

From this directory run `cargo run --locked --example discovery`. The example starts with two equal answers. One arm may reuse an existing rule to learn an extension. The other can still execute the rule. After the same lesson, one original capability is retained and one new capability differs. The example uses a deterministic in-memory fixture.

For a local consumer add `knotrail-learn = { path = "../knotrail/crates/knotrail-learn" }` under dependencies, adjusting the relative path to your checkout.

1. Supply a `Plan` identifying the producer and protocol, immutable start, ordered panel, discovery source and ordered lessons. Each lesson specifies seeds, budget, evidence and offers. Scope keys identify offers, values identify sources. The target may occur once per lesson and must appear somewhere.
2. Implement `Subject` with an isolated session per `reopen`. Read actual observations in `inspect`. In `withhold`, remove only discovery eligibility for the designated source. All measured execution outputs and other starting observations must stay identical. The assigned eligibility must hold through the final observation. If baseline scores are available, preserve their ordered case identities through the final assessment. Use an empty baseline vector when only final scores are available.
3. In `advance`, return a `Step` describing consumed inputs, observed opportunities and deterministic results. Include ordered evidence identity in `evidence.digest`, a positive count in `evidence.rows`, and resulting revision in `result.pin`. Report actual work separately from budget limits in the decision record. Keep wall times outside the deterministic trace.
4. Call `compare(&subject, &plan)`. The coordinator runs control and withheld histories, reopens the original for an independent restoration run, then repeats the withheld arm. Each complete trace must match its replay. An absent target is inconclusive. Protocol drift fails the comparison.

Inspect acquisition lineage with `Trace::history()` and discovery eligibility with `Lesson::offers(source)`. Eligibility, execution authority and measured effect are independent. A source being offered alone establishes no causal contribution.

## Qualify observed results

```rust
use knotrail_learn::qualify;

let control = vec![("one".into(), Some(1)), ("two".into(), None)];
let changed = vec![("one".into(), Some(0)), ("two".into(), Some(1))];
let report = qualify(&control, &changed).unwrap();
assert_eq!((report.degraded, report.gained_coverage), (1, 1));
```

Both `qualify` and `qualify_scores` require unique case IDs in identical order. Larger scores are better. Negate costs first. The first function uses exact integer differences and the second accepts finite real scores. Neither treats absence as a score. Read coverage alongside gross gains, losses and signed change. When no pairs have scores, net zero conveys no accuracy information. The consumer sets its acceptance criteria.

## Evidence and limits

Use `replay::reopen` with a verified Knotrail store and the expected commit in canonical hex. It opens that exact revision through Core. A consumer using an external experiment ID must verify the identity at its own boundary. Experiment receipts carry observations, while the consumer owns its graph, persistence and execution semantics.

The coordinator checks reported evidence and decisions. It cannot verify undisclosed reads, enforce an adapter's work accounting or establish independence of its test population. Storage for the retained traces grows with steps and observations. Matching uses an ordered set of case IDs and takes O(n log n) time and O(n) extra space. Each successful comparison runs four sessions sequentially. Production cost qualification remains open.

The package includes two frozen discovery schedules and one historical measurement fixture. No production consumer, research algorithm, dataset or legacy database reader is required to run the tests. Run `cargo test --offline --locked` after caching dependencies.
