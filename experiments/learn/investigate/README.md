# INVESTIGATE/1 | Buying evidence after losing trust

A learner that only observes selected actions may never find out when a rejected computation becomes useful again. Occasional paid trials helped in this synthetic setting, especially after a lasting switch. **The stronger claim that a longer forecast reliably teaches a better purchasing rule remains open.** On eight refits, including later consequences improved on immediate valuation four times, tied twice and lost twice.

This is a standalone Rust simulation. It reuses measured INVENT-006 costs, the INVENT-007 demand generator and its three-receipt adaptation rule. It changes no production code. See the [protocol](PROTOCOL.md) and [deterministic ledger](results/study.json).

## What changed

Each decision has a fresh parent. The learner carries forward its assessment of each ordered pair of prior workloads. When the ordinary rule abstains or predicts that replacement will lose, a trial can force the replacement. Every trial incurs actual simulated service, a replacement bill, a monitoring charge and a quoted fee. Only execution can return a receipt. No advance demand signal enters the new policies.

Two learned policies use the same teaching branches. At one sampled position in each nine-decision block, if eligible, replay from origin with and without a trial. Continue both with the same per-time random coins. Estimate the difference in billed costs either immediately or through up to 16 further decisions. The learner groups past examples by the prior, suspension, a recent contradiction of any prior, and the current fee category. It buys only with at least eight matching pairs and a positive mean saving. The quote, votes and released receipts are available at decision time. Current workload, phase, future charges and evaluation labels are hidden.

## Replication

Mean **millions of visits saved against never investing** over 72 decisions. Each setting uses the same 224 new streams, 32 per panel. Static is the best of nine schedules on separate tuning data. Random buys with probability ¼ and periodic buys every fourth eligible decision. Each exploratory policy can buy at most 12 trials. Realised purchases differ.

| Extra price or condition | No trials | Random | Periodic | Tuned static | Immediate | With continuation |
|---|---:|---:|---:|---:|---:|---:|
| No fee | 153.90 | 132.21 | 125.12 | 166.10 | 206.51 | 206.51 |
| 64 old blocks | 153.90 | 121.00 | 113.11 | 162.07 | 202.34 | 202.34 |
| 512 old blocks | 153.90 | 42.50 | 29.05 | 153.90 | 178.65 | 178.65 |
| 16 or 256 old blocks | 153.90 | 107.35 | 99.20 | 158.17 | 191.10 | 213.59 |
| Variable, four-step feedback | 150.74 | 104.40 | 96.50 | 150.74 | 171.29 | 171.29 |
| Variable, outage after trial | 153.90 | 88.13 | 75.11 | 153.90 | 209.66 | 209.66 |

The outage forced 1,401 incumbent decisions, including 140 positive votes. Each setting has its own fitted table. The static winner bought only on suspension for the first, second and fourth rows, and chose no trials elsewhere. Under variable prices the continuation rule bought 6.29 trials on average. Similar volume controls bought 6.18 at random and 6.13 periodically with one-in-eight schedules, saving 123.38M and 127.15M. The original controls averaged 0 for never, −6.44M for always, 132.57M for the fixed prior and 380.35M for unattainable hindsight.

### Where the variable-price result came from

| Panel | No trials | Tuned static | Immediate | With continuation |
|---|---:|---:|---:|---:|
| Stable | 398.72 | 398.72 | 398.72 | 398.72 |
| Temporary reversal | 112.90 | 64.42 | 159.17 | 169.42 |
| Permanent switch | 112.90 | 64.42 | 87.86 | 341.70 |
| Independent demand | 0.76 | −3.38 | 4.88 | −12.09 |
| Sibling-only shift | 106.88 | 46.35 | 150.41 | 60.70 |
| Missing prior pair | 199.36 | 390.90 | 390.90 | 390.90 |
| Feedback blackout | 145.79 | 145.79 | 145.79 | 145.79 |

The continuation rule beat tuned static on 98 streams, lost on 30 and tied on 96. Gains of 13.48 billion visits offset losses of 1.07 billion. It paid for 1,410 trials, 456 against a negative vote and 954 on suspension. Of these 554 failed even before extra fees. The blackout concealed the reversal and prevented a challenge.

Only one teaching group switched the purchase decision between the two learned rules. With a negative prior, negative vote, recent contradiction and low quote, 124 teaching pairs lost 78.55M immediately but gained 128.01M later. Buying in that group was sensitive to which examples were observed.

### Additional checks after seeing the results

**Keep the trial, withhold its receipt.** At the first trial against a negative vote in each of 128 qualifying replication streams, keep the purchase and every cost up to it fixed. Returning its receipt saved 755.81M subsequent visits in total, helping 67 streams, hurting seven and leaving 54 unchanged. Temporary reversal contributed +629.89M, permanent switch +327.93M, sibling shift zero and independent demand −202.01M. A separate refusal changed the remaining budget too. The purchase versus refusal contrast saved 720.81M overall. The two extra replays cost 2.15 trillion visits. These are selected events, with no claim about all purchased evidence.

**Refit on fresh draws.** Eight new training blocks and alternate randomisation for prices, timing and exploration shared one fresh evaluation set. The pivotal purchase was accepted in four fits. Only one changed from negative immediate value to positive longer value. Continuation averaged 203.68M, ranging from 194.96M to 212.05M. Pooling across fees gave 195.71M and ignoring recent challenges gave 181.83M. A hand-written rule designed after inspecting the primary result scored 209.24M. This limits the case for a learned policy. The refits reused one exam set and are not independent replications of the entire study.

## Economics and limits

One old block costs 16,990 visits. Replacement costs 12,984,908 and each selected-action measurement costs 28,099, even if late or missing. Every run includes initial acquisition, both prior windows and all subsequent service. Teaching under variable fees cost 23.96 trillion visits including screening and both complete branch prefixes. Static tuning cost 7.33 trillion. The 12.41 billion deployment gain over tuned static is small relative to either bill. **Lifetime repayment was not demonstrated.** No CPU or I/O estimate is folded into interpreter visits. Pairing, simulated exact billing, finite workloads and a fixed policy menu bound the result. The same demand generator supplied both training and evaluation. No empirical claim about external consumers follows.

## Replay

Use Rust 1.88 and a populated offline Cargo cache in this folder.

```sh
shasum -a 256 -c SHA256SUMS
cargo test --offline --locked
cargo run --offline --locked | cmp - results/study.json
```

Eight tests cover 756 archived control fields, independent event billing, causal timing, blocked and missing observations, support, paired training charges and stored interventions. See [receipt fields and source pins](RECEIPTS.md).
