# INVENT-003 and INVENT-004 · What made the helper useful?

**A search taught only four powers selected a multiplication loop as its intermediate computation.** It worked because the loop counted down the small operand. A second implementation with identical measured products and identical total work failed when called on a growing accumulator.

This is a bounded program synthesis result. The learner received a language, a budget and a place for one helper. It discovered the helper body and how to call it. Whether to create a helper slot at all remains a design choice. These experiments are local, synthetic development work with exposed test designs.

## INVENT-004 · Teaching the result alone

Each task started in a separate process with a new empty repository. The search received integer triples. The only power lessons were (2,2) → 4, (3,2) → 9, (2,3) → 8 and (3,3) → 27. No helper labels, operation names, multiplication instruction or repeat instruction entered the solver. The independent evaluator supplied the target functions, teaching panels and final scoring. The identical (2,2) case is compatible with several laws.

| End-to-end task | Examples | Selected helper h(u,v) | Caller | Helper check | Caller check |
|---|---:|---|---|---:|---:|
| x to the power y | 4 | uv | Start at 1 and call h(x, result) y times | 256/256 | 24/24 |
| x² + y | 8 + 1 | u² | h(x, 0) + y | 256/256 | 100/100 |
| x²y | 8 | −uv | h(y, h(x, x)) | 256/256 | 100/100 |

The helper checks characterise the selected programs **after** discovery on 7…22 squared. The power check uses bases 2…7 and exponents 7…10. Polynomial checks use 7…16 squared. These fixed panels are disjoint from the lesson and probe pairs. No statistical generalisation or unlimited arithmetic claim follows. The square-plus task had three possible behaviours. The worker requested (0,0) and received 0. Twelve helper classes still supported the remaining behaviour. In the third task two classes survived. The tie order selected a negative product. For inputs (3,4) the logged calls were h(3,3) → −9 and h(4,−9) → 36. Cutting either call site independently blocked 100/100. Cutting the power call site blocked all 24 positive-exponent tests. Restoring the uncut request reproduced the original results exactly.

### Search and computational cost

The supplied machine has three writable registers, two immutable input copies, unit 1, initial output 0 or 1, checked copy/add/subtract, a zero branch, a halt and freely enumerated successors. Up to three instructions per program, 96 visits per invocation, two inputs and one potential helper. A call writes the result of helper(source, previous destination) to that destination. The child has its own budget. Candidate graphs are connected from entry with a structural route to halt. There is no specified counter or backward edge.

| Power search pass | Programs or pairs | Instruction visits |
|---|---:|---:|
| Direct primitive control | 1,304,172 | 38,711,662 |
| Unlabelled helper generation | 1,304,172 | 150,399,496 |
| Joint search | 298,977,456 | 10,136,411,671 |
| Total | 301,585,800 | 10,325,522,829 |

Direct search found zero fits. Of the primitive programs, 673,986 returned a value on every 0…6 grid point. The search kept the cheapest representative per 49-output vector, breaking work ties by enumeration order. This produced 719 helpers. The caller generator enumerated 2,352,564 programs once. The lessons require both inputs to matter. Discarding callers without any call, any output write or any read of either required input leaves 415,824 per helper. Visits include early exits, lesson and grid evaluation and nested calls. They exclude catalogue construction, grouping, persistence and independent checks. No efficiency advantage is claimed over a larger flat solver. The direct control has fewer available instructions than a caller and helper together.

Eight pairs fitted the four power lessons. Four were total on the grid, all using a single retained helper. The search requires one resulting output vector. For each helper and caller signature it keeps the least grid work, then compares combined length, caller grid work and helper order across representatives. The finite grid cannot prove identity beyond its scope. No hypothesis filtering uses the fresh scores.

### A consequential tie

Reversing the equal-work helper tie convention still gave eight fits, with **zero** total on the probe grid. This changes the representative throughout the bank. A separate, exploratory recovery check only reopens classes where a caller fitted the lessons and failed totality. Exactly one class qualified. Recomputing the helper bank with opposite tie order and testing just that class (415,824 more pairs) recovered the exact original Core pin without additional observations. This retry incurs another 150,399,496 generation visits and 22,640,384 pair-search visits.

Holding the successful caller fixed isolated the cause. Both helpers gave the same 49 answers for 490 visits each. The first costs 3u+1 steps and the other 3v+1 within their domains. At 2 to the sixth power the last call is h(2,32). It needs 7 or 97 steps. With 96 allowed, the second helper cannot perform the exit test. This substitution lost 13/49 complete power-grid answers. Raising only the child budget to 32,768 in this diagnostic restored all 49. The restored fitted model itself still has the original budget.

**Practical implication.** Record which arguments are expensive and how a consumer supplies them before treating two definitions as interchangeable. Total cost and present answers concealed an important operational distinction here.

### Reopening and reuse

The first Core commit contains the selected helper and the end-to-end observations tagged as outer lessons. A subsequent commit adds the caller and its native callee edge. The helper has no independent training labels. The order of commits records the result of joint search. It does not establish that multiplication was acquired chronologically before seeing the power objective.

Reopening the power-derived helper and offering it on x²y enabled a different caller that passed 100/100. Without the offer the direct search found no fit. Removing the offer again restored the direct result. This is a diagnostic search, with no new commit. The distinction between a search offer and execution is deliberate.

## INVENT-003 · Choosing what to promote before the next task arrives

An independent labelled library of eight Core repositories supplied the promotion study. It was never passed into joint synthesis. See [the protocol](PROTOCOL.md) for the library, histories and controls. The worker credits an acquired definition once for each earlier task on which it enabled an unambiguous caller where the bounded direct search could not. The learner receives no future examples, inputs or names when ordering candidates. This uses an explicit empirical success count. The rule itself was supplied.

Two prior histories were frozen and hashed before subsequent scoring. History A contained several product-related tasks and two linear tasks. Product had the highest incremental credit, four. It was chosen in every cyclic age order. History B contained only linear combinations. Product had zero credit and was never chosen. The same later power task succeeded under A and failed under B.

| Promotion policy | Power | Six-task coverage averaged over eight age rotations |
|---|---:|---:|
| None | 0% | 0/6 |
| Random single offer, exact expectation | 12.5% | 1/6 |
| Most recent | 12.5% | 1/6 |
| Previous two contextual probes, A | 0% | 2/6 |
| Previous two contextual probes, B | 12.5% | 1/6 |
| Largest observed output vocabulary | 50% | 2.5/6 |
| Previous incremental success, A | 100% | 3/6 |
| Previous incremental success, B | 0% | 2/6 |
| All, shared budget, original ordering | 100% | 5/6 |
| All, unrestricted caller passes | 100% | 5/6 |
| Single-offer hindsight oracle | 100% | 5/6 |

The eight rotations are dependent order controls on the same six tasks. Under the restricted comparison each policy gets the same direct pass plus up to 415,824 candidate slots. Sharing over eight definitions allows 51,978 slots per definition, using the same shuffled prefix. The contextual policy uses the two most recent historical task probes, since current examples are unavailable. This is an adaptation of contextual ranking under the pre-target constraint. Under the chosen seed, sharing used 318,725,108 instruction visits across the six tasks, full passes used 920,958,120 and learned A used 366,783,520. These are schedule totals reconstructed from the matched matrix. The schedule comparison excludes learning the priorities. The exhaustive prior credit matrix alone took 37,046,112 candidate tests per history, about 1.25 billion visits for A and 1.22 billion for B. No lifetime saving established.

An additional 16-order sensitivity test for the shared budget found powers in 6/16, both polynomial tasks and two linear tasks in 16/16 and 5x+y in 0/16. Sharing solved four or five tasks in every order. Prioritising product helped one goal while missing useful alternatives. The best policy depends on the expected task mix and budget. Neither policy is ready for production.

## Reproduce

Run `sh check.sh` with Python 3.10+, Rust 1.88.0 and the locked Cargo dependencies available offline. It builds the experimental Rust worker, generates fresh graphs, compares the JSON receipts and replays the INVENT-002 controls. The order-sensitivity and selective retry studies were added after inspecting the primary results. They reuse exposed data. Output includes timing-independent work counts.

* [Execution and control-flow search](../derive/src/bin/transition.rs) and [joint search and promotion](../derive/src/bin/transition/invention.rs)
* [Power](results/power.json), [reversed tie](results/reverse.json), [recovery and child budget control](results/retry.json), [square plus](results/squareplus.json), [squared product](results/squaretimes.json)
* [Nested call records and cross-task reuse](results/audit.json), [frozen A](results/A.json), [frozen B](results/B.json), [qualification decisions](results/decision.json) and [order sweep](results/sweep.json)

The JSONL command is `transition PATH`. The worker reads a Core repository on each request. A study audit takes the caller pin in the last step of the corresponding report. Each dynamic call records its step, instruction site, Core node, callee edge, entry, ordered values, output and visits. It does not attest independently to the provenance of each argument. A read cut [site,0] interrupts before that instruction at every encounter. It is a diagnostic intervention on the reopened graph. The invocation log and the static graph measure different things.

The optional 42-second silent film is generated by film.py with Pillow, local macOS fonts and FFmpeg. Its promotion comparison is from the earlier INVENT-002 control. The other scenes illustrate the new power search. The moving counter depicts progress schematically.

Core and the released Learn crate remain unchanged. The research worker uses public Core storage and Learn replay. No layer registry, migration, new release or consumer qualification is implied.
