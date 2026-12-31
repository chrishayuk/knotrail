# BENCH-045–060 · Learning what to investigate

31 December 2026 · Development experiments · Core 0.10.2 · Learn 0.1.0 unchanged

**The strongest result is also a warning.** With the right candidate family, a deterministic investigator identified every one of 164 binary computations within ten observations. When we removed the correct computation one at a time, it reached false agreement in all 164 worlds. A separate investigator with a richer vocabulary detected every omission within three additional observations. That same challenge barely helped against isolated exceptions.

The campaign exercises [the revised programme](../campaign/README.md) at development scale. The methods, generator bounds and exploratory follow-ups are visible here. There is no sealed test, universal learner or production promotion decision.

## Reproduce offline

With cached locked dependencies for experiments/learn and experiments/learn/derive, Rust 1.88.0 and Python 3.12, run from the repository root.

```sh
experiments/learn/inquiry/check.sh
```

This builds the public research executables, repeats the previous 3,496 paired score checks, runs DERIVE, STRUCTURE and CONTEXT with two independent histories each, and compares the four new scientific outputs byte for byte. The comparison includes Core revision identities. The default needs no consumer repository, private model or external dataset. The script prints a temporary directory with the full execution receipts. For machine costs, set BIN to the absolute release binary directory and run python3 -B economics.py from this directory. Performance is outside deterministic checks.

[Investigation results](results/investigate.json) · [Discovery and revision](results/discovery.json) · [Challenges and inheritance](results/challenge.json) · [Composition and consequences](results/qualification.json) · [Cost sample](results/economics.json)

## What the worker actually does

The [Rust worker](../derive/src/bin/investigate.rs) takes an ordered matrix of competing computations' integer responses, query prices and observed (column, answer) pairs. It never sees the separate truth vector in a fixture. Candidate outputs are supplied or enumerated in the experiment. This is a finite, extensional representation. The worker cannot invent an arbitrary executable from it. Earlier arithmetic workers still provide graph-executed invocation and composition.

Within the observations, exclude inconsistent rows. Count unordered pairs of survivors predicting different outcomes for each allowed probe. Maximise this count per unit cost, breaking ties by lower cost then earlier probe. This is a fixed strategy with no learned ranking parameters. Duplicate rows retain their multiplicity. The independent bit-mask baseline must match each worker choice. Zero cost marks an unavailable probe. Agreement is assessed even on unavailable columns.

| Knowledge state | Operational definition in this experiment |
|---|---|
| Established | Evidence is present and one candidate survives. A particular output can also be established by unanimity among several survivors |
| Provisional | Multiple supported candidates and a separating permitted probe remain. Budget may still prevent purchase |
| Underdetermined | No active evidence, or multiple survivors with no permitted distinguishing probe |
| Contradicted | No supplied candidate explains all active evidence |

A survivor may contribute to the next question even where the agreement field withholds an answer. These are conditional scientific states. They do not grant deployment permission. Every stop describes a finite catalogue and observation contract. One probe can be established while the explanatory identity remains unknown. The receipt distinguishes budget, contradiction, identification and no distinguishing probe. A rejection records evidence eliminating a candidate even if another explanation survives.

### Reproduce the initial example

Send this JSON line to the investigate executable without a path.

```json
{"rows":[[4,0,2,5,5,8],[4,0,1,6,6,16]],"costs":[1,1,4,1,2,0],"observations":[[0,4],[1,0]],"budget":5}
```

The columns are (2,2), (0,0), (1,1), (2,3), (3,2), (4,4). The two initial observations agree. Column 3 distinguishes the rows for one unit. Answer 5 selects addition, 6 selects multiplication, and 7 contradicts both. With no permitted separating probe the worker abstains. With zero budget and permitted separating probes it reports budget exhaustion.

With a new native database path argument, wrap the same panel in a fit request. Use returned revision pins in subsequent process invocations.

```json
{"op":"fit","panel":{"rows":[[4,0,5],[4,0,6]],"costs":[1,1,1],"observations":[[0,4],[1,0]],"budget":2}}
{"op":"read","pin":"PIN"}
{"op":"append","pin":"TIP","observation":[2,5]}
{"op":"withdraw","pin":"TIP","occurrence":2}
{"op":"restore","pin":"TIP","occurrence":2}
```

Indices are zero-based. Fit observations are free initial evidence. Append charges even for a repeated reading. Withdrawing evidence never refunds work. Every mutation requires the tip. Read accepts historical pins. Core stores typed probe, candidate, status, budget and evidence nodes with ordered uses linking each observation to its probe. Learn reopens the exact revision. The worker rechecks eligibility and state. Restoring a withdrawn occurrence restores content with a new pin. Only use disposable repositories produced by this worker. Panels are bounded at 4,096 candidates, 2,048 probes and 4,096 observations.

## Discovery and reconsideration

| Bench | What ran | Result and limit |
|---|---|---|
| 045 | Two opposed slot mappings with equal values, order changes and disjoint occurrence IDs | 384 reference selections and 1,152 source changes verified. The evaluator applies the acquired slot before payload lookup. No language emission |
| 046 | Replayed the two equal derived fives, a separate literal and shared consumers | DERIVE distinguished provenance, blocked an individual use or a whole producer, checked exact recomputation and restored prior state |
| 047 | Inner and outer perturbations and bypasses, followed by actual graph execution | 384 necessary inner, 768 outer and 384 bypass controls. The separate computational test passed 64 arithmetic executions and 16 required-edge withdrawals with exact restoration |
| 048 | Withheld direct addition/multiplication examples, taught indirect bridges | Both bridges give 4/4. Removing either gives four abstentions. The transposed teaching table stays ambiguous |
| 049 | Context polarity, correlated distractor and XOR, cold append | The CONTEXT replay retains tied subsets, resolves them with crossed evidence and recovers the relevant attribute pair. Binary frames, arithmetic and 150 grouping laws supplied |
| 050 | Competing explanations, nonseparable rows, wrong answer and exact revision restoration | The initial example separates all four states. A wrong answer invalidates both rows without assigning blame to a particular observation |
| 051 | Six ungrouped binary fields. Generate all 16 binary truth tables over each of 15 pairs, collapse equivalent functions on all 64 inputs | 240 descriptions yield 164 distinct behaviours, including constants and unary rules. No pair hint, but arity bound, binary fields and truth-table enumeration are supplied |
| 052 | Cross old groups versus final scopes with qualification on all versus changed outcomes in 128 generated histories | Old grouping gains 417 and loses 296 cases. Final scopes gain 1,033 and lose zero. The changed-only gate has no effect because unchanged cases contribute exactly zero to this additive rule. Final scopes were supplied and deliberately aligned with correctness |
| 053 | Two opposite completions, three known corners and one affordable distinguishing probe, 32 shuffled orders | 64/64 resolved with one query, uniform 10/64, fixed 8/64. Uniform among separating probes also solves 64/64. When unaffordable or unavailable the stop reasons differ |
| 054 | Remove the true rule, change arity or inject one isolated exception | See challenge table below. Detecting a wrong explanation alone does not identify a replacement |
| 055 | Equal answers from repeated versus independent support, followed by withdrawal | Same initial outputs, then abstention versus retained answers. A separate cold read and restore recovered dormant evidence. Knowing which of eight witness bits will matter covers 2,048/2,048 requests versus 256 for first, fixed rank or latest and 261 random. Targeted storage has advance knowledge of the contract |
| 056 | New opaque fragment vocabulary and a changed consumer | Independent confirmation rejects the apparent advantage over the best fixed length. See below |
| 057 | Compare three frozen schedules against the incumbent under complete simulated continuations | Committing to the best of the three improves 146/256 with no loss by construction. Immediate-score switching to repeated use loses 45. This full-suffix oracle is expensive and privileged |
| 058 | Once, repeated, random, forced-prefix and exhaustive five-step execution | Once wins 130, repeated wins 106, 20 ties. Forced versus own-feedback terminal scores disagree in 207/256. No general permission rule follows |
| 059 | Cold integration plus separate cumulative histories | 15/15 repaired under the single-error assumption. Inheritance can help or hurt at equal coverage |
| 060 | One frozen worker across three independently supplied panels | Full response vectors recovered on all supplied targets. Identity can remain unresolved and a cheaper plan exists |

### BENCH-051 and 053 · Information versus search

| Strategy | Complete out of 164 | Total queries |
|---|---:|---:|
| Fixed order | 40 | 1,510 |
| Uniform random | 88 | 1,480 |
| Uniform among separating probes | 152 | 1,314 |
| Indexed pair split | 164 | 1,220 |
| Indexed minimax | 164 | 1,220 |
| Worker | 164 | 1,220 |
| Exhaustive, unrestricted | 164 | 10,496 |

One seeded random trajectory per possible target, ten observations except exhaustive. Score the whole response vector. The worker does not outperform indexed fresh investigation. In a separate 512-row test, nine independent binary distinctions have redundant tests at prices 1, 2 and 5 plus constant probes. Under a budget of 12, eight shuffled layouts each resolved in nine unit probes. Nine is optimal because each answer yields at most one bit. The indexed baseline matches. Random among separating probes resolved 18/512 trials across the eight layouts, raw random 0/512. The repeated trials are not 512 independent environments.

### BENCH-054 · Challenge even apparent certainty

After observing the initial failure, we tested a broader challenger. Enumerate all functions of any three fields, collapse duplicates to 4,524 behaviours and keep those agreeing with the observed prefix. Pick the unseen input on which the largest number dispute the incumbent. This exploratory challenger uses an external research bitset index. Its cost and vocabulary exceed the main worker's. No test labels enter the ranking.

| Hidden defect | Initial false agreements | Broad challenge, 1 / 3 / 8 checks | Uniform, 1 / 3 / 8 | Farthest input, 1 / 3 / 8 |
|---|---:|---:|---:|---:|
| Correct row omitted | 164 | 134 / 164 / 164 | 51 / 105 / 152 | 66 / 86 / 158 |
| Three-field parity | 20 | 20 / 20 / 20 | 9 / 16 / 20 | 18 / 20 / 20 |
| One unseen response flipped | 164 | 4 / 11 / 15 | 2 / 12 / 31 | 4 / 7 / 22 |

The broader family includes the first two types of truth. It exhausts disagreement after catching only 15 isolated exceptions. Continuing with random unused probes eventually finds all 164 at 4,815 checks versus 4,648 for uniform alone. Eight checks with fallback catch 28. An exhaustive independent sweep is sufficient on these finite worlds. No claim of absence follows from failing to find a defect within budget.

### BENCH-059 · Integrated cold histories

Each possible pair of fields defines a hidden XOR. One free observation starts each history. Learn chooses inputs until the full candidate family agrees. The first acquisition got all 848 unobserved answers correct across 15 histories. A wrong observation on a fresh input then causes global contradiction. Try every single-occurrence deletion. Eleven histories immediately admit a unique repair. In four histories two repairs compete. The investigator chooses separating probes among the surviving repair hypotheses, requiring five further observations in total. Only then withdraw the uniquely implicated observation. The final 960/960 answers agree with the original truth. Reversing evidence order preserves the diagnosis while discarding the newest observation in that reversed order fails every time.

Every mutation and read uses a fresh process. The investigator checks historical predictions, the repaired pin and restoration of the contradictory content. The graph retains the evidence, status and alternatives. The Python experiment enumerates repairs and requests observations. This is a bounded procedure assuming exactly one erroneous observation and accurate follow-up replies. There is a temporary loss of coverage during contradiction. It cannot distinguish persistent environmental change from corruption on this evidence.

In a separate repeated-task test, each environment has twelve seeded histories of 24 tasks. Inherited search asks about the last identified field pair first, keeping every globally admissible rule eligible. If the prior cannot separate any more candidates, use the full set. Fresh search uses indexed pair separation. A reselection may pick the same pair again. The shuffled control samples a previous success, and the unrelated control uses disjoint fields from the previous success.

| Requirements | Fresh / inherited, eight-probe cap | Unrestricted fresh / inherited queries, 288 successes each | Tie-only inheritance, capped |
|---|---:|---:|---:|
| Stable pair | 288 / 234 | 2,114 / 1,746 | 288 in 2,081 |
| Reselect every four | 288 / 187 | 2,109 / 1,839 | 288 in 2,103 |
| Independent pairs | 288 / 152 | 2,116 / 2,344 | 288 in 2,124 |

With stable relationships, unrestricted inheritance saves 17.4% of observations. With independent relationships it costs 10.8% more. The exploratory tie-only policy uses the previous pair only to break equal maximum global splits. The 24-stage runs use the paired bitset baseline in memory. They do not establish cold graph persistence across all 24 tasks.

### BENCH-056–058 · Vocabulary and continuation

QLM lexical acquisition 53cdea4a, docs/lexical-acquisition.md, reports 20,662 retained out of 294,837 candidates. The observed examples include happy (631 occurrences, 0.22 bits, declined), un (1,969, 243.64, kept), the little (150, below 0.001, declined) and the little girl (91, 2.95, kept). The selection follow-up 9c0604d4 motivates requalifying after a consumer change. These reports motivate the test. No new QLM training or reserved data were used.

Generate three independent samples of 1,800 four-symbol sequences with a noisy two-symbol dependency. Consider every observed suffix up to length three. Train smoothed conditional counts, select by more than one bit of total check gain versus the consumer, and apply the longest retained match on test. Against a uniform consumer, 82 of 84 pass and save 1,769.33 bits. Fixed length two saves 1,891.43. Replacing the consumer with a strong supplied predictor makes the old set lose 47.09 bits. Requalification drops 78 and still loses 2.56 bits. Withdrawal wins at zero. Independent fragment tests are a poor substitute for qualifying the final combination. The suffix generator is supplied.

The separate continuation control uses 256 random deterministic transition tables, a fixed starting state and five steps. Each policy executes on the states it generates. Compare the entire suffix, including an exhaustive 32-schedule upper bound. Qualify the computation together with its context, permission schedule and continuation policy. See also [the observational Zero and QLM comparisons](../campaign/README.md). The schedules are supplied and the oracle sees terminal consequences.

### BENCH-060 · Independent fixtures

All three producers supplied development fixtures in the same format. The evaluator removes truth before the worker sees any panel. It also runs every initially compatible row as a possible truth. The exact dynamic programme maximises the number of fully determined response vectors within budget, then minimises total cost under uniform surviving row IDs. Costs are experimental units. The cold replay uses each producer's designated target.

| Source | Eligible rows | Worker complete | Worker total cost | Exact plan total cost |
|---|---:|---:|---:|---:|
| Maths, budget 10 | 8 | 8 | 80 | 72 |
| Maths, budget 9 | 8 | 0 | 48 | 72 |
| Lexical, budget 10 | 8 | 8 | 56 | 48 |
| Zero, budget 10 | 13 | 13 | 46 | 46 |

* Maths supplied two contexts with four grouping choices each from MATH-019. Its independent check motivated the lower budget. Greedy selects probes 1 and 7, spends six, then cannot afford 8. Fixed probes 1 and 10 identify all eight for nine. Lower total spending on unresolved cases is not an efficiency win.
* Tokenisation supplied eight synthetic retrieval rules varying case handling, history length and tie order. Two final probes are unavailable.
* Zero supplied move responses from 18 actual policies on 64 public probes, revision 1d1f669, search-study/xiii/results/c-0-out.gz. Thirteen initial survivors represent ten distinct vectors. Four policies are indistinguishable on the designated history after probes 54, 29, 33 and 35. All 64 answers agree. This identifies behaviour on the panel without establishing game quality.

The same frozen executable served all three. Maths independently verified all eight compatible rows and Tokenisation checked the first separating probe against the frozen binary. These are independent fixture suppliers with Learn-side scoring. No production adoption or independent deployment is implied.

## Computational and storage cost

The deterministic worker reports candidate checks plus response reads. The 164-world run used 3,785,280 such operations. These omit sorting, serialization, graph work and the independent checker. Missing counters for other methods mean unmeasured. The separate host sample in economics.json uses 82 targets consistent with one free lesson, 528 purchased probes and identical paths. In-process indexed search took 18.4 ms plus 0.81 ms index construction. The JSONL worker took 317.1 ms including full panel resubmission and the harness. The comparison includes interface overhead and cannot isolate Rust compute. The worker materialises typed columns and rewrites the candidate declarations on every native update. One graph grew from 389,120 bytes to 2,457,600 after seven cold appends. No compaction claim. Reusing a revision-scoped index and measuring incremental writes are higher priorities than shipping this research policy.
