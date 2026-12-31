# INVENT-007 | When should a learner stop trusting its investment rule?

Across a temporary reversal, suspending a contradicted rule removed ten of twelve bad investments, but also missed six more worthwhile ones. Letting the learner adopt the opposite rule after three consistent observations recovered more value. **The price and availability of feedback determined whether adaptation paid.** This isolated simulation reuses measured INVENT-006 visit counts. It makes no change to the authority worker or native models.

## Results

Mean millions of interpreter visits saved per 72 decisions against never investing. Each column uses the same 32 streams per row. Never scores zero throughout. Lag is one decision and the calibrated monitor costs 28,099 visits per request. The final column grants perfect foresight without monitoring costs.

| Panel | Always | Static | Monitor only | Defer | Adapt | Adapt + conditional probe | Always probe | Hindsight |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Stable | 40.67 | 399.73 | 397.71 | 397.71 | 397.71 | 397.71 | 137.87 | 399.73 |
| Temporary reversal | 40.67 | 146.80 | 144.78 | 177.90 | 224.57 | 258.24 | 137.63 | 399.73 |
| Permanent switch | 40.67 | −106.13 | −108.15 | 111.27 | 311.14 | 328.69 | 138.12 | 399.73 |
| Independent demand | 24.21 | 11.77 | 9.75 | 4.29 | −0.77 | 86.14 | 129.62 | 391.06 |
| Sibling only in middle phase | −284.52 | 110.67 | 108.65 | 171.87 | 171.87 | 185.24 | −9.48 | 266.49 |
| One unsupported prior pair | 40.67 | 199.87 | 197.84 | 364.40 | 364.40 | 383.69 | 137.87 | 399.73 |
| Reversal with feedback blackout | 40.67 | 146.80 | 144.78 | 144.78 | 144.78 | 144.78 | 137.63 | 399.73 |

**Recovery has a cost.** In the temporary reversal, the static rule made all 24 middle decisions incorrectly and recovered immediately at the second switch. Adaptation made eight errors after each switch, six missed savings and two bad investments. It suspended eight decisions in each changed phase. Mean savings across the three phases were 132.57M, 46.00M and 46.00M. Across all 72 decisions, gross savings were 265.81M and gross losses 41.24M. Delaying feedback four steps reduced net savings from 224.57M to 191.53M. If missing receipts reveal no contradiction, confidence persists through the entire failure.

**Monitoring has a break-even price.** On this reversal, adaptation beats static only below 1,108,204 visits per receipt at lag one, holding actions fixed. Charging an additional 12,984,908 visits to repeat the entire replacement trial for every receipt gives a net **loss of 710.34M** against never. At that price adaptation lost on all seven panels.

**Deferral can cut off the evidence needed to recover.** In an additional sensitivity after scoring, only executed investments returned paid feedback. Adaptation made 12, 2 and then zero investments across the three phases. Once the two positive contexts contradicted their priors, suspension prevented further updates. The two initially negative contexts never generated evidence. Savings fell to 112.90M, below static. Conditional probes restored some opportunities for 151.51M saved. This additional test left every original ledger entry unchanged.

**Conditional probes** cost 1,087,360 visits each. Sixteen per reversal stream, including 8.375 declined on average, increased gross savings to 326.06M and gross losses to 67.81M. The break-even price against unprobed adaptation is about 3.19M per signal on these draws. A hypothetical sensor reports heavy relevant demand with a 25% independent flip rate. Its supplied correlation explains why even independent demand can become predictable. The monitor has no access to this contemporaneous signal unless it buys a probe.

## Design and accounting

See [frozen protocol](PROTOCOL.md) and [ledger](results/ledger.json). Each decision gets a fresh parent. The only persistent state is a rolling record of paid feedback per ordered pair. A strong supplied rule predicts heavy demand for unlike counts in two completed windows. Monitor only pays for receipts while following that rule unchanged. Defer suspends a contradicted rule until three confirming observations. Adapt can also accept three opposing observations. An unsupported pair requires three agreeing outcomes. Conditional probing fills only unsupported or suspended decisions.

Every decision includes 3,285,680 initial visits, both observed windows at 16,990 visits per block, any feedback and diagnostic charges, a 12,984,908 replacement bill if selected, and subsequent service. Service costs 16,990 or 11,109 per block on the old or new implementation. Sibling service costs 5,371 either way. Both implementations passed the measured finite checks in INVENT-006. This experiment assumes equal answers when repeating those blocks.

Requested feedback reveals the completed workload after the specified delay. The simulator uses the measured price table to compute a payoff sign even for foregone investments. That is an explicit full-information assumption. Low-price monitoring assumes access to prior calibration and charges one old and one revised reference block. The high-price sensitivity buys a fresh trial each time. Both charge missing and end-of-stream requests. No estimator CPU, model storage or I/O is converted to visits. Streams share the same rules and often differ only by ordering. They do not support population inference.

The ledger reports totals across 32 streams per condition and phase. Divide by 32 for the means. The baseline can be recovered as total plus net saved. The 75% sensor and the lag and price assumptions are experimental inputs. No mechanism for discovering those cues or a universal threshold is established.

## Maths handoff

The public MATH-LEARN-UNIFY-004 report motivated the reversal and unsupported-pair controls. All five supplied handoff files matched SHA256SUMS, including REPORT.md at `1ebd260916568753cdcd2c8b63ece11e2d66849925560000c2e97bbd430f58cb`. Its reported six-way evaluation earned 192/192 tasks versus 120/192 pooled. At 32M per task the difference is 2,304M before the reported 28.92M visit saving. That combined gain falls short of 3,326M training visits if charged exclusively. Withholding six familiar-value combinations left 48 decisions unsupported and 72 tasks completed. The binary reversal made zero of sixteen best choices. These are reported outcomes. No reserved cases or private archive contents were used or re-executed. The simulation tests a separate binary rule.

## Reproduce

The included native.json is a byte-identical copy of INVENT-006 results/native.json. Use Rust 1.88 with cached dependencies from this directory.

```sh
shasum -a 256 -c SHA256SUMS
cargo test --offline --locked
cargo run --offline --locked | cmp - results/ledger.json
```
