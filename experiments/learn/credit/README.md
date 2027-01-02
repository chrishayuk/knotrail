# LEARN-CREDIT/1

This isolated experiment uses Knotrail fingerprints and Learn's paired qualification. It changes no production API. Each consumer supplies the intervention and the observations. Higher scores are better. Units and populations remain separate.

## Contract

Retain a trusted `Plan` before comparing outcomes. Bind the producer, consumer, protocol, origin, use, evidence, ordered case identities, budget, seed if applicable, scoring unit, assumptions and arm fingerprints. Supply each arm through `Receipt::capture`. A missing observation occupies its original slot with `None`. Comparing receipts checks identity, order and content. Fingerprints detect drift against retained records. They cannot authenticate the producer or prove it performed the declared intervention. Intervention fingerprints can identify experimental recipes, distinct from native revision pins.

`compare` computes after minus before on matched cases and retains signed deltas, totals, gross gains and losses, and directional coverage. Read `effect` for the estimate. No joint observations means no estimate even when the underlying empty sum is zero. A measured failure to finish can score zero for feasibility and remain missing for correctness.

`decompose` uses only cases observed in all three arms for its identity. It reports availability patterns and the full E/W pair comparison independently. The identity holds up to floating point rounding. Changing the baseline can redistribute credit without changing the endpoint effect.

| Question | Contrast | Deterministic control result |
|---|---|---|
| Information | Enabled E minus base replacement B at fixed rival weights | −0.15134 bits |
| Allocation | B minus withheld W with the share assigned to the rival | +1.03838 bits |
| Total execution | E minus W on those same five cases | +0.88704 bits |
| Continuation | Repeat minus once after a common first move | Two roots improve, three regress, net −1 terminal score |
| Acquisition | Offer a different instruction in a fixed two-slot vocabulary | Two capabilities gained, one lost, one retained |
| Computational | Compare feasibility within three steps | Four of seven counters finish with unit decrement, all seven with double decrement |

The mixture assigns 25% to base, 25% to the tested payload and 50% to a rival. Additional controls rotate payloads or substitute the rival's complement. Scores are log2 target probabilities. The search enumerates four two-step programs per task and reserves input 7 for assessment. These fixtures illustrate interpretations and possible sign reversals. Aggregate QLM and Zero reports cannot establish matched support or replay, so neither is used as a trace.

## INVENT-004 archival check

Under fixed child fuel 96, substituting the helper in the power caller raises correct completions from 36 to 49 across 49 input pairs. All 36 common outputs are correct in both arms. At higher fuel the original completes all 49. Recorded visits including failures fall from 3,337 to 1,960. Twenty-five pairs save 1,472 visits, eleven add 95, thirteen tie.

Offering the helper yields one qualified square-times program versus zero in the direct search. The recorded replay satisfies x²y for all 100 held inputs. This is **one** acquisition comparison. Full enumeration grows from 1,304,172 to 2,352,564 candidates and from 38,663,591 to 101,358,618 visits. Vocabulary and work differ. This establishes feasibility within the recorded search spaces without establishing equal-work savings. Checks verify pinned records and their reported outputs without rerunning native discovery.

## Reproduction

Run here with Rust 1.88. The tests recompute all archived comparisons offline from the included receipts. Running without arguments generates the synthetic cases alone. To rebuild the combined record, set `INVENT_RESULTS` to the original directory containing the pinned retry.json and audit.json.

```sh
cargo test --locked --offline
cargo run --locked --offline
cargo run --locked --offline -- "$INVENT_RESULTS" > /tmp/credit-rebuilt.json
cmp results/credit.json /tmp/credit-rebuilt.json
```

The synthetic origin includes the runner's source bytes. A source change invalidates byte-for-byte replay. Floating point library differences can also affect exact comparison across platforms.
