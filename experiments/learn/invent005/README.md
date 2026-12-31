# INVENT-005 | Choosing the structure of an executable computation

A finite search can decide when to introduce calls and can arrive at different decompositions for the same endpoint. In this development study the advantage over the strongest inline control is confined to four tasks involving powers. The final unsuccessful search consumes the whole remaining budget. There is no evidence here for a general lifetime saving.

## One endpoint, two histories

For a fresh repository we supplied only the 49 final values of x^y + x²y. No intermediate examples or operation names went to the worker. On (2,7) the first branch called a helper on (2,2), obtaining −4. A second call on (7,−4) returned 28. The other branch used a positive product helper seven times to return 128. The outer sum returned 156. The complete computation took 104 visits.

Giving priority to already acquired programs in the curriculum led to +4 instead. Both branches shared the positive helper. The two versions agreed on every held answer **and on every per-input visit count** over 24 cases (4,674 visits, 252 nested calls per version). Blocking either callee independently in the fresh version removed all 24 answers. Blocking the shared callee did the same in the curriculum version. Clearing each temporary cut restored the full cold response. Replaying the curriculum in fixed candidate order also produced the two-helper version. The different call graphs can arise from search order. Neither helper count is a minimality result.

See [the recorded contrast](results/contrast.json), [fresh search](results/single.json), [ordered promotion](results/reuse.json) and [fixed order](results/fixed.json). The first two helper loops decrement the first operand until zero while subtracting or adding the second. Their product interpretation is limited to inputs that terminate within fuel and signed integer range.

## Acquisition and execution

| Task | Primitive only | Two direct fragments with join | Extended inline | Priority schedule | Nested calls on held inputs |
|---|---:|---:|---:|---:|---:|
| x+y | 100 | 100 | 100 | 100 | 0 |
| xy | 100 | 100 | 100 | 100 | 0 |
| x^y | — | — | — | 24 | 204 |
| x²y | — | — | 100 | 100 | 200 |
| x²+y | — | 100 | 100 | 100 | 0 |
| x³+xy | — | — | 100 | 100 | 200 |
| x³+y³ | — | — | 100 | 100 | 400 |
| x^y+y^x | — | — | — | 24 | 312 |
| x^y+xy | — | — | — | 24 | 204 |
| xy² | — | — | 100 | 100 | 200 |
| x^y+x²y | — | — | — | 24 | 252 |
| x⁴+x²y+y³ | — | — | — | — | — |

Entries count exact cold answers. Each acquired task passed all tested pairs. A dash means no total training fit in that search. The four power tasks use x from 2 through 7, y from 7 through 10. The others use 7 through 16 on both axes. The priority arm returned 796 correct answers on acquired tasks out of 896 requested positions overall. The missing 100 belong to a single unsolved task. These related tasks share input panels and are development evidence.

A further boundary probe distinguishes missing coverage from numerical errors. With 96 instructions per activation, (31,1) yields 31 while (32,1) cannot finish the nested product. (32,0) still returns one with the product disabled. (1,31) finishes in 218 aggregate visits while (1,32) exhausts the caller. Fuel is per activation. Aggregate visits include child instructions.

## What the learner chooses

The Rust worker receives anonymous scalar tables in fixed row order on 0…6 squared. Every stage gets the same search options. No previous fit repository enters a fresh run. The indexed search retains the lowest measured training work for a signature and uses deterministic first ties. When enabled, it first tries the previous winners' bodies and their dependencies. It next tries the entire paid cache. On failure it searches one candidate helper at a time, putting previous eligible winners first. Each expansion admits all total caller signatures and retries the target. It stops at the first successful bank. The fixed control keeps the same cache and ignores winner priority. Six later tasks in the priority schedule were solved from the retained set alone. Several useful bodies were also available incidentally from earlier scans.

The comparison in [study.json](results/study.json) builds all catalogues explicitly. Primitive search allows up to three instructions per body, initial output 0 or 1, input copies, unit, zero tests, copy, addition, subtraction and arbitrary reachable control flow. Caller search adds one call opcode that can occur multiple times or inside a loop. The outer expression can select one result or add or subtract two results with ordered x,y bindings including repeats. A caller can call one primitive program. Maximum path depth is three counting the join. No arithmetic recognisers are in the search. The experiment supplies branching, bounded execution, allowable call and join structure, and a hand-written expand-on-failure policy. The policy does not learn the number of levels, the stopping rule or a promotion objective.

The 719 primitive output classes each keep one cheapest representative per tie convention. An exploratory filter promotes cyclic candidates having at least 14 distinct grid outputs, 14 helpers per convention. First ties solved 11 tasks. Last ties solved seven. Paying to expand both sets restored 11, without improving on first ties. Only the winning structures and their exact dependencies are committed to the model. Agreements on the grid do not authorise global substitution.

After seeing the initial comparison we added [a stronger inline control](results/inline.json) and the isolated mixed endpoint. The inline control can duplicate program fragments freely, route one fragment's scalar output into either or both ports of a second, then join up to two such chains with addition or subtraction. It cannot insert an inline fragment into another fragment's loop. It solved seven tasks, against three with the shallower join. Its 700 common held answers took 46,750 visits versus 48,250 with priority. The comparison isolates a grammar difference. An unrestricted flat machine might solve more. No general necessity for named helpers follows.

## Work charged

| Schedule | Evaluated candidates | Interpreter visits including catalogue checks | Residual and direct probes |
|---|---:|---:|---:|
| Priority through task 11 | 1,719,996 | 353,647,612 | 10,883 |
| Fixed through task 11 | 2,967,468 | 936,067,756 | 58,467 |
| Priority through task 12 | 7,125,708 | 2,889,581,730 | 133,258 |
| Fixed through task 12 | 7,125,708 | 2,889,581,730 | 170,662 |

Each schedule first enumerated 1,304,172 machines, then generated 2,352,564 caller templates once. Static viability admitted 415,824 per helper. Candidate totals include evaluated pairs and primitive attempts. They exclude the separate template generation pass. The first expansion used one helper versus four. The last failure forced both schedules through all 14. All visits include failed candidate executions. The two-tie exhaustive diagnostic cost 5,708,702,549 visits across both catalogues. Inline used 150,399,496 primitive visits and 358,166,087 additional visits across 2,584,805 chains, caching first-fragment results, yielding 131,613 signatures. It has a different search space and coverage.

On one shared macOS ARM64 run, priority and fixed reached task 11 in 1.85 and 4.49 seconds. Including task 12 and graph publication, the totals were 13.68 and 13.63 seconds. Inline took 3.85 seconds. These are single process measurements inside the worker, excluding JSON, independent evaluation and verification. Residual vector arithmetic, indexing and graph work enter elapsed times separately from interpreter visits. Times are diagnostic only. The long-run horizon decision is tested separately in LEARN-CONSOLIDATE-001. This experiment does not choose between the inline and caller grammars by predicted lifetime cost.

## Reproduction

Run `sh run.sh` from this directory with Rust 1.88, cached dependencies and Python 3.10+. The harness uses new temporary paths, checks each training grid and measured execution cost, reads native Core commits in fresh processes through Learn replay, exercises callee cuts, compares exact restoration and checks five deterministic receipt sets. The worker requires trusted locally generated repositories. A cut is transient denial of a callee definition during execution. It leaves the native graph and the discovery catalogue unchanged. The graph is committed once per experiment after the sequence. Mid-curriculum restart remains untested.

[The development protocol](PROTOCOL.md) predates the stronger inline and isolated-endpoint controls. All programs run through the research interpreter of native graph instructions. The library and Core contain no arithmetic-specific learning changes.
