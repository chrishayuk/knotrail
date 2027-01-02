# Seven historical learning questions

[The regression tests](tests/historical.rs) generate their evidence in memory. Run them from the repository root with the locked dependencies cached.

```sh
cargo test --offline --locked --manifest-path experiments/learn/Cargo.toml --test historical
```

The questions come from the seven programmes indexed in `REPRODUCE.md` on the historical bundle's `archive-evidence` branch at `0de51f4` (original source `0a2c461`). The paths below are relative to its `evidence/` directory. See the [archive instructions](README.md#fixture-provenance-and-retirement) for the original experiments. The tests require no archive, consumer data or historical engine.

| Programme and report | Original observation | Independent check |
|---|---|---|
| linear · `dec27/linear/report.md` | Running statistics recover noiseless linear rules in a few observations. | Repeating one input leaves slope and intercept unidentified. Adding a distinct input recovers both coefficients for two rules. Each beats the fitted constant on four extrapolation cases. |
| discover · `dec27/discover/report.md` | Bounded enumeration misses some expressible compositions. | Six trials exhaust one- and two-factor products. Thirty include four factors. The larger search recovers a cubic on three unseen inputs. Neither search recovers addition. |
| replace · `v09/replace/report.md` | Disabling the most influential term can misidentify a faulty one. | In a balanced factorial design the larger ablation loss points to a term that was already accurate. Correlation with the residual selects the other term for repair. Its replacement reduces squared error by 400 across 50 held-out cases. Repairing the first term makes the total worse. |
| reuse · `v09/reuse/report.md` | Useful regions shorten some searches and displace others. | With 12 trials per task, adding a product atom saves one trial on one task, costs two on another, and enables a fourth-degree target. Adding a sum atom instead loses one solution. |
| hypotheses · `v09/hypotheses/report.md` | Several expressions survive the frozen `square_bits` stream. A different input can resolve them. | On zero and one the first three positive powers agree. Searching a small grid for disagreement identifies the square with one additional observation and corrects nine of eleven evaluation cases. |
| substitution · `v09/substitution/report.md` | Equality from tick zero can miss state lost on a later switch. | A running sum restarted after three observations loses five on each remaining tick. Carrying over the prefix sum restores every output. |
| continuation · `v09/continuation/report.md` | Continuing after correction preserves subsequent outputs. A dropped correction is detectable. | Reopen the initial, stale and corrected accumulator commits by immutable pin in one native store. Check all three subsequent outputs and the distinct sequence produced by the stale pin. |

## Interpretation

The first six checks use public Learn qualification on outcomes from small Rust models. Losses and trial counts are negated. Exhausting a search yields an absent score, so a missing solution affects coverage independently of paired cost. Search enumerates ordered products on a 5 × 5 integer grid. The reuse test supplies the extra atoms directly and measures candidate count only. It makes no claim about discovering a good library or paying for its construction.

The substitution check models the historical timing hazard in plain Rust. It makes no claim about a fault in current Core. Continuation exercises Learn's public `replay::reopen` on Core revisions in memory. It omits process failure, disk recovery and partial saves. The original seed populations, timing results, noisy inputs and legacy engines are outside these checks. Each asserted number comes from the new finite case.
