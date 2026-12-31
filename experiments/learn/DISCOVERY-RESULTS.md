# How much of a library should guide discovery?

**A small working set recovered old programs in this finite world.** Two teaching examples selected at most 16 certificates from histories that retained all 108 distinct rules per learner. On 16,000 fresh stages, contextual promotion achieved 15,451 successes against 12,240 with the most recent 16. Of the 3,211 additional successes, 3,210 occurred on repeats. The most useful result is selective recovery. We have little evidence of faster acquisition of unfamiliar rules.

These are experimental consumers of Learn 0.1.0 and Core 0.10.2. No production algorithms, new public Learn operations or consumer dependencies. The [protocol](DISCOVERY.md) records the original hypotheses, then two follow-ups prompted by the results. Deterministic results and machine timings have separate checks.

## 021–022 · The same discovery order at lower cost

The reference [scan](src/bin/cumulative/search.rs) asks two questions per proposal. Where did this exact rule last appear, and was a required composition available? Compilation takes the most recent of **either** compatible offer. An older exact match can lose to a newer component. The [indexes](src/bin/discovery/index.rs) preserve this distinction.

* Core 0.10.2's public `knotrail::postings::Postings` indexes rule IDs with reversed arrival positions as owners. The first owner is the latest. The same public facility indexes contextual responses below. Bucket creation order alone would mishandle reacquisition.
* Direct addressing uses 904 machine words for this exact grammar. The map, selector, composition, branch and fold ranges are disjoint. This representation assumes dense bounded identities.
* Both update a known-atom mask, a table and a recency list per rule family on each admission. Updating a duplicate scans that family's distinct list. For ordinary priority search, emit known rules newest first and fill the remaining places from eight stable buckets. No comparison sort is needed. A non-full prefix can still require scanning the catalogue. Shuffled control priorities retain the stable full sort.
* The archive owns immutable programs. A changed promotion set gets a new index in its own order. No Core changes are required. Core's computation indexes describe graph declarations and dependency order. They supply no decision about discovery eligibility. These derived indexes are disposable.

For **each** implementation, 6,912 schedule comparisons covered 3,117,568 positions. Both complete orders and capped prefixes matched, including shuffled priorities. Checks also covered compilation parents throughout the catalogue, first certificates, winners, failures, counterexamples, teacher work, every newly acquired program's held answers and interpreter counts. Lookup counters were excluded deliberately. Seeds 1–32 ran both 8 and 100 stages. The original cumulative, horizon, follow-up and selective reports still reproduce byte-for-byte. See [receipts and timings](reports/discovery/timing.json). Held counts per seed are ordered as inherited 8, inherited 100, shuffled 8, shuffled 100.

| Stages | Scan CPU µs | Core CPU µs | Direct CPU µs | Direct / scan | Fresh CPU µs | Scan and indexed certificates / attempts |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 10.9 | 12.3 | 15.4 | 1.39 | 11.2 | 16/16 |
| 2 | 35.5 | 44.0 | 38.4 | 1.10 | 25.5 | 32/32 |
| 4 | 197.8 | 273.1 | 126.3 | 0.66 | 94.1 | 64/64 |
| 8 | 653.8 | 835.3 | 363.1 | 0.56 | 252.5 | 128/128 |
| 10 | 1,414.2 | 1,672.4 | 632.8 | 0.46 | 464.9 | 143/160 |
| 25 | 4,878.9 | 4,612.3 | 1,475.1 | 0.30 | 1,191.1 | 329/400 |
| 50 | 15,079.8 | 10,304.3 | 2,897.2 | 0.20 | 2,396.3 | 602/800 |
| 100 | 49,195.1 | 20,793.0 | 5,782.8 | 0.12 | 5,242.8 | 980/1,600 |

One arm64 Mac, Rust 1.88 release, 12 balanced order rotations per cell. CPU medians per batch of 16 histories include process overhead amortised across batches, generation, index construction, update, compilation of candidates, teaching, retention and disposal. Ratios use paired rows. Stages 1–8 use the original curriculum. Stages 10–100 are prefixes of the hundred-stage curriculum, including its schedule generation. Timing excludes build, correctness audit and held scoring. The scanner borrows its library directly. BENCH-013 included cloning. Compare within this table.

First measured wins over scanning were at four stages for direct addressing and 25 for Core. These are sampled points, not universal thresholds. Direct won all 12 pairs at every measured length from four onward. Core won 11/12 at 25 and 12/12 at 50 and 100. **Uncapped fresh first success still used less CPU than direct indexing at all lengths**, even with 15,953 versus 771 candidate trials at eight stages. Fresh got a certificate on every attempt. Long-run performance per success therefore differs further. A lower candidate count alone does not settle economics.

## 023, 024, 026 and 028 · Promotion, changing requirements and duration

[Independent trajectories](reports/discovery/promotion.json) use seeds 17–32 for 100 stages and new seeds 33–48 for 1,000. Each hundred changes the selected ordered pairs and branch ordering while retaining the same maps. A certificate needs all teaching cases. Count a success only on all 16 held cases as well. The 48-candidate cap applies to all arms except exhaustive. Search counts include failures. Extra promotion work is separate. The learner receives the rule family, grammar and observations. The task identity is available to the independent assessor and to the final archive lookup control only.

| Promotion | 100 stages / 1,600 | 1,000 stages / 16,000 | First encounters / 1,728 | Candidate trials over 16,000 | Final keyed / 1,728 |
|---|---:|---:|---:|---:|---:|
| Empty | 247 | 2,514 | 308 | 709,185 | 1,094 |
| 4 | 821 | 7,868 | 843 | 471,181 | 1,713 |
| 8 | 1,255 | 12,417 | 1,355 | 312,062 | 1,728 |
| 16 | 1,264 | 12,240 | 1,318 | 378,839 | 1,728 |
| 32 | 1,257 | 12,331 | 1,296 | 489,757 | 1,728 |
| 64 | 978 | 8,358 | 971 | 599,555 | 1,651 |
| 128 | 978 | 8,634 | 904 | 588,061 | 1,111 |
| Full | 978 | 8,802 | 904 | 585,780 | 960 |
| Context | 1,264 | 15,451 | 1,319 | 138,452 | 1,728 |
| Swapped probe answers | 1,108 | 7,550 | 1,108 | 548,715 | 1,505 |
| Online UCB1 | 1,264 | 15,135 | 1,319 | 192,977 | 1,728 |
| Random choice | 1,264 | 14,588 | 1,319 | 233,502 | 1,728 |
| Exhaustive | 1,600 | 16,000 | 1,728 | 7,475,200 | 1,728 |

The contextual policy uses the first two flag-off teaching cases to count 0, 1 or 2 matching outputs per earlier program. Break ties by recency. Supply up to 16 in chronological order. This deliberately informative cue identifies much of the composition while leaving the conditional branch unresolved. It costs two extra observation accesses per stage. Swapping the answers controls for using equally many probes. The choices of probe, cap and family are supplied.

The contextual learner solved 1,232, 1,458, 1,566 and 1,595 of 1,600 in the first four centuries and all 1,600 in each subsequent century. Only 108 distinct structural tasks occurred per history. The late plateau reflects repeated access in a fixed finite environment. Window 8 led bounded windows on first encounters, and Recent 16 led those windows on the shorter panel. Neither warrants a default.

UCB1 chose context 10,250 times in 16,000 trials and beat random choice. It fell 316 successes short of the fixed contextual rule. Its reward was a teaching certificate, with no held feedback or work penalty. This test changed target programs while preserving map semantics. It does not evaluate arbitrary concept drift. Keep learned allocation experimental.

### Cost of contextual selection

Direct contextual scoring executed 29,974,760 extra primitives. The [follow-up cache](src/bin/discovery/probes.rs) executes each new certificate on both probe inputs once and adds three Core postings for the pair and individual outputs. Select from at most 16 owners per bucket and backfill from recency. Only the latest 16 in a matching bucket can enter the result. The pairs have priority over partial matches. Archives and evidence remain independent. A changed input pair requires a rebuild and the experiment refuses stale reuse. Maps are fixed within a history.

The cached run matched the ordered promotion and decision digests, trials, outputs scored exact and keyed totals throughout both panels. Insertions cost 61,804 additional primitives on the long panel and lookup visited 285,815 posting entries. The [paired timing](reports/discovery/context-timing.json) includes all 16 thousand-stage histories, assessment, archive audits, receipt construction, indexing and teardown. Median CPU was 329.6 ms for rescoring, 85.2 ms indexed, 77.3 ms Recent 16 and 94.0 ms exhaustive. Rescoring took 3.82× indexed CPU in the median pair and was slower in 12/12 rows. Indexed beat exhaustive on CPU in 11/12 rows, with 549 fewer successes. This is a different workload from 022.

### Independent matched-history check

[New seeds 49–64](reports/discovery/paired.json) compare the two offers on the **same** archive before every decision. Only the named parent advances. Direct and indexed selections matched exactly at all 32,000 comparisons.

| Advancing parent | Recent 16 exact | Context exact | Gains | Losses | Gains from actual older exact calls |
|---|---:|---:|---:|---:|---:|
| Recent 16 | 11,771 | 15,189 | 3,418 | 0 | 3,418 |
| Context | 14,774 | 15,171 | 398 | 1 | 397 |

Both policies solved exactly the same 1,242/1,728 first encounters under either parent. Every difference was on a repeat. The two sets of comparisons share generated tasks. Do not pool them as independent evidence. Every history retained 108 distinct programs, with 646–980 certificates counting repeats. Each decision promoted at most 16. A successful exact parent reached 473 certificates back. The archive key control tests availability with the right key supplied.

**Counterexample, seed 61, stage 271.** The correct composition (3, 0) was learned at stage 71. Sixteen newer certificates for (5, 3) and its branches also answered the two probes with (15, 1). Their third answer was 11 instead of 5. The contextual shortlist excluded the old rule and ranked the correct new proposal 49th. Recency alone ranked it 48th. The cap was 48. A regression test preserves the failure. Testing an extra cue on new data is a future question.

## 025 · Dormant recovery

After 128 distractors, direct execution of the old branch still passed 32/32. Full promotion kept it eligible but recovered 0/32. Recent 16, the swapped-probe control and fresh search each acquired 5/32, with zero calls to the old branch. Context recovered 32/32 with 32 actual calls to the original certificate. Giving the oracle its identity also recovered 32/32. All histories used the same exhaustive setup, 2,113,536 candidate evaluations in total. See the recovery tables for delays 1, 8, 24, 48, 80 and 128.

## 027 · EXPRESS-style reference identity

A separate [native repository experiment](src/bin/selective/express.rs) fits the BENCH-017 positional and tagged selectors from graph observations. It persists the evidence, rule, ordered uses, consumer and source identities. A fresh process reopens five commits and resolves standing and target before reading the payload. The fit is recomputed only for an independent audit after scoring. Four seeds × four identifiable cues × four rotations × two consumers × four fitted states × five payload conditions give **2,560 checked traces**, including 320 expected withdrawals. A sibling consumer remains active. Equal-valued rewires, selective edits, refusals on ambiguous and contradictory evidence, restoration of the redirected state under a distinct commit, and stale-head rejection all passed. The [receipt](reports/discovery/express.json) binds commit and ordered trace digests.

This uses the supplied EXPRESS-style operation in an independent synthetic interpreter. It establishes neither consumer parity nor acquired multi-hop composition. It changes no public library API. Promotion remains a discovery filter. Retained programs can execute through old links even when no longer promoted.

## Replay

With dependencies cached, Rust 1.88 and Python 3.10+ on a POSIX host, run from `experiments/learn`.

```sh
cargo +1.88.0 test --locked --release --offline
./check-discovery.sh
python3 -B discovery.py --time --context-time > local-timings.json
```

The script prints the directory containing the raw schedules summary, per-stage success tapes, paired evidence and cold graph repository. The last command is optional and collects new hardware-dependent samples. The checked reports retain the two timing series from separate runs. No timing is a correctness threshold.
