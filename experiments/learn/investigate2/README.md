# INVESTIGATE-002 | Can ordinary feedback teach when to buy evidence?

**The most useful observation was the last trial result in the same context.** The first learner paid for extra exploration and lost to an inexpensive existing rule. A follow-up learned from receipts the existing rule had already purchased and saved work. In a final fresh test, simply repeating a recent trial sign edged out the fitted table. The evidence supports testing this simpler control first.

All figures are deterministic simulated interpreter visits using INVENT-006 prices. Each comparison has eight training groups and 1,792 paired assessment histories of 72 decisions each. Numerical results across sections use different seeds. The primary design was fixed before scoring. The later tests were designed after seeing the preceding results. See [protocol](PROTOCOL.md), [accounting](RECEIPTS.md) and [results](results/study.json).

## 1. Extra exploration did not repay its costs

The existing Hand rule can invest when a computation is distrusted, using recent contradictions and a quoted price. Each executed investment buys a delayed sign. The learner sees only its own selected action's metered result. Declining produces no label. Assessment uses separate paired histories unavailable to the learner.

The primary Explore rule updates a table from its own purchased trials and overrides one in sixteen otherwise rejected opportunities in expectation. Training lasts 42 service histories per fit. On assessment the table is frozen, exploratory overrides stop, and each history starts with fresh short-term votes. Scores below are mean millions of visits saved against never investing, after all deployment charges.

| Rule | Normal | Four-step lag | Silent monitor | High fee | Shifted demand |
|---|---:|---:|---:|---:|---:|
| Prior alone | 130.40 | 130.40 | 130.40 | 130.40 | 130.40 |
| Adapt without trials | 153.96 | 150.46 | 129.46 | 153.96 | 153.96 |
| Periodic trials | 126.56 | 123.89 | 109.28 | 87.25 | 118.48 |
| Random trials | 123.09 | 119.56 | 99.87 | 79.53 | 113.21 |
| Buy only on suspension | 156.28 | 152.80 | 144.52 | 132.89 | 123.52 |
| Hand | **211.68** | **201.70** | 144.52 | 178.72 | **163.12** |
| Learn passively from Hand | 196.59 | 172.71 | 144.52 | 178.72 | 148.03 |
| Online without overrides | 182.52 | 178.28 | 144.52 | 178.72 | 133.96 |
| Explore | 192.79 | 176.92 | 144.52 | 178.72 | 144.24 |
| Explore from a declining start | 191.79 | 178.18 | 144.52 | 178.72 | 159.02 |
| Invert the learning signs | 26.76 | 22.69 | 0.12 | −42.91 | 26.76 |

Explore lost to Hand on all eight fits. In the temporary sibling-only workload it saved 164.67M versus 49.85M for Hand. After a permanent switch it saved only 81.95M versus 306.44M. Fewer bad investments came with many more missed opportunities.

| Explore charge across eight fits | Billion visits |
|---|---:|
| Full training service | 2,821.91 |
| Same service with Hand | 2,809.96 |
| **Extra training bill** | **11.95** |
| Extra deployment bill | 33.84 |
| **Lifetime disadvantage** | **45.79** |

The 937 overrides consumed 28.98B in plans, service, monitors and fees. Subtracting the old service they displaced gives a 7.24B direct loss. That figure is already inside the training bill. Subsequent choices also diverged. No unchosen branch supplied a training target.

## 2. When a receipt was recent, its sign mattered

This follow-up retained Hand for the first trial. A result received within the last twelve decisions for the same ordered context split the original table into prior success and prior failure. Without support, Hand remained in force. Recent learned only from Hand's normal receipts, preserving every training action and charge. Brake is a simple alternative that suppresses a purchase after a recent failed trial. Margin falls back to Hand near estimated break-even. Flipped reverses only the recent sign used to select the learned entry on deployment.

| Fresh comparison | Normal | Delayed | Shifted |
|---|---:|---:|---:|
| Hand | 213.26 | 202.25 | 164.77 |
| Brake | 221.16 | 208.53 | 184.68 |
| Recent | **227.55** | **210.71** | 179.06 |
| Margin | 223.85 | 209.11 | 175.36 |
| Flipped | 196.85 | 190.96 | 148.36 |

In normal service, Recent beat Hand and Brake on all eight fits. Against Hand, 702 histories improved, 175 regressed and 915 tied. Gross savings of 29.87B offset 4.26B of losses. Relative to the local Hand decision it accepted 1,791 additional trials and vetoed 1,798. Across actual histories the changed decisions caused 3,517 additional and 2,174 removed investments, including later routine use.

**Marginal acquisition cost depends on who needed the work.** If Hand service was already required, fitting Recent added zero interpreter visits, 1,260 table writes and bookkeeping. Deployment made 13,392 lookups. CPU and storage are unpriced. Charging the entire service exclusively to learning costs 2.81 trillion visits. At the observed mean deployment saving, the eight fits together would require 196,601 similar histories to repay that bill, versus 1,792 examined. This extrapolation assumes unchanged demand.

## 3. A cheaper challenger

Retain the follow-up fits. On another fresh block, Echo adopts a positive trial sign or declines after a negative sign, in the same context for twelve decisions. Without a fresh sign it uses Hand. EchoCheap also requires a low quote for repeat purchases. Both require the same paid monitoring and neither fits a table.

| Final challenge | Normal | Delayed | Silent | High fee | Shifted |
|---|---:|---:|---:|---:|---:|
| Hand | 212.02 | 201.00 | 145.94 | 178.73 | 163.37 |
| Brake | 219.07 | 206.72 | 145.94 | 178.73 | 182.57 |
| Recent | 225.89 | 210.00 | 145.94 | 178.73 | 177.24 |
| Echo | **228.57** | **212.34** | 145.94 | 178.73 | **192.08** |
| EchoCheap | 216.90 | 205.34 | 145.94 | 170.33 | 182.54 |

Echo beat Recent in five of eight groups. Across histories it won 243, lost 112 and tied 1,437, saving 4.80B overall. Silent feedback erased the distinction. These controls share demand rules, prices and history structure. The design supplies receipt identity and a time window. It establishes neither a generally useful expiration period nor cross-consumer transfer.

## Reproduce

Use Rust 1.88 and cached dependencies in this directory.

```sh
shasum -a 256 -c SHA256SUMS
cargo test --locked --offline
cargo run --locked --offline | cmp - results/study.json
```

The eight tests include independent per-action billing, 252 archived INVENT-007 checks, selected-only timing, expiration, frozen tables, exact passive-service parity and paired cost identities.
