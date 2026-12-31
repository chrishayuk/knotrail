# INVENT-REPRESENT-001–016 · Finding a reference point

**The higher-budget procedure recovered the coordinate system used by the earlier hand-built observer.** On 2,048 new generated endgames it selected the same moves as the supplied immediate-win control. The initial procedure learned a useful but incomplete alternative. The successful procedure was designed after inspecting the initial review scores. It remains exploratory.

[Open the interactive evidence viewer](results/Geometry.html) · [Map of all 13 conditions](results/Geometry.md) · [Native IDs and 39 counterexamples](results/concordance.json) · [Held results](results/evaluation.json) · [Historical regression](results/regression.json)

## 001–004 · Starting from absolute observations

Each legal action supplies one integer key. The only other inputs to induction are the absolute occupied cells (column, row, side) and the eventual yes/no result under a fixed continuation. The learner does not receive the landing row, distance, directions, symmetry, winning lines, game outcomes at intermediate times or verifier verdicts. It sees a separate example for every legal action. P1 acts first on a nonterminal board with six spaces left. P1 then plays the first legal column in the supplied centre-first order. The opponent can choose every legal reply. A guaranteed win means P1 wins against all these continuations. One label is available for each action through offline enumeration.

The [Rust search](../src/bin/addresses.rs) receives no game-specific tests. It independently constructs one expression for each integer field. It may retain the field, add, subtract or multiply it by the key or by a count of rows matching that key in any of three fields. Category is retained. This gives 13 × 13 possible programs. Integer coordinates, enumerated actions, equality, counting, arithmetic, separate channels and conjunction/disjunction are supplied. No reference point is preselected.

The highest-scoring program under the larger review computes

    u = column − action
    v = row − count(records whose column equals action)

Gravity makes the count equal to the landing height. The resulting pair addresses each recorded observation from the proposed placement. Those two subtractions can be read and executed from the graph. The learner has selected an executable representation within a finite grammar. It has not learned the primitives, independently formulated the invariance principle or invented an unlimited observation language.

### The first search missed it

[Primary protocol](PROTOCOL.md) · [First control](SECONDARY.md) · [Larger review](FINALISTS.md) · [All 169 primary trials](results/grid_fit.json) · [Finalists](results/deep_fit.json)

* Fit on 2,048 earlier teaching roots. Rank on the next 1,024 using one point per matched positive, minus eight per matched negative. Up to 128 observation types survive a support threshold of 12 and ranking by positives divided by support plus four. Search pure conjunctions, shortest first. Each length has 160,000 prefix probes. The primary considers up to 64 rules. Its winner subtracts the column and **multiplies** row by column height. It matched 445 positives and 41 negatives, scoring 117. The conventional two subtractions scored −85.
* Let each candidate stop at its best prefix on the same review cohort. Multiplication still won with 344 positives and nine negatives, scoring 272. Two subtractions ranked third, scoring 115. Both procedures refit their winner on all 6,144 teaching roots with support 32 and up to 128 nominations. The primary and prefix models produce identical decisions.
* For the exploratory procedure, take the best eight programs from prefix review. Use all 6,144 teaching roots, up to 320 channels and six million probes per length through triples, then two million at length four. The previous 1,024 challenge roots serve as a separate, previously exposed review. The best prefix for two subtractions matched **1,094 positives and no negatives** with 13 clauses. The multiplication alternative matched 1,006 and two negatives with 44. All 128 refitted proposals for the winner went to independent verification. The checker retained exactly the first 13. No rule count was supplied.

The larger review simultaneously changes sample size, support threshold, channel limit, work budget and review population. This experiment cannot assign the ranking reversal to any one change. The two successful subtractions were familiar to the investigators. The control and higher-budget procedure were fixed in writing before opening the new scores. An independent fresh study should freeze all of these choices in advance.

## External verification and individual preservation

[Verifier](verify.py) · [Recorded assessments](results/checks.json) · [Fresh-process execution](evaluate.py)

The checker independently evaluates the inverse image of each proposed test at every possible landing. For a condition to pass, every feasible landing must yield enough uniquely located friendly cells to complete a line. Ambiguous locations give no positive evidence. This is sufficient and conservative. Failure leaves the condition unproved. The verifier receives the learned program after fitting. Neither its directions nor its tests enter induction.

The operational comparison requires each clause to pass on all three board sizes. All certified alternatives win immediately. If none matches, retain the frozen original policy. This supplies a preservation argument for prior guaranteed wins under the specified continuation. Priority and fallback are external. Playing uses only present observations and direct predicates. The offline scorers and certificate checker never choose a move during play.

The original 12,288 positions are reproduced exactly from the prior public generator. The additional 2,048 positions continue the same stream without reflected repeats. The independent Python scorer agrees with the Rust environment on all 5,486 new legal actions. Roots can share histories. These are generated endgames, with no competitive rating or ARENA result.

| Method | Winning actions identified / 2,326 | Guaranteed wins / 2,048 | Gained | Lost |
|---|---:|---:|---:|---:|
| Frozen incumbent | — | 1,436 | — | — |
| Prior 28 absolute placements | 668 | 1,506 | 70 | 0 |
| Scrambled cell addresses | 0 | 1,436 | 0 | 0 |
| Primary or variable prefix | 1,269 | 1,531 | 95 | 0 |
| Primary qualified for 7×6 only, post hoc | 1,682 | 1,588 | 152 | 0 |
| Higher-budget review | 2,326 | 1,703 | 267 | 0 |
| Manually translated absolute placements | 2,326 | 1,703 | 267 | 0 |
| Supplied tactical test | 2,326 | 1,703 | 267 | 0 |

The higher-budget choice changed 459 moves and matched the supplied control's complete action digest. The primary qualified 29 clauses on 7×6, 23 on 8×7 and 29 on 9×6, with 23 in common. The 7×6-only row is an offline scope diagnostic without a grant. Requiring one shared set gives up 57 wins here. Keeping local certificates alongside transferable ones deserves a direct test.

## 005–012 · What transferred, what changed and what it cost

* The larger review retained every one of the 13 earlier geometric patterns, now acquired from absolute observations. All 13 are closed under horizontal reflection, 10 under a quarter turn and 12 under a half turn or vertical flip. These are post-fit set intersections. Gravity prevents a general rotation argument. No rotation operator was learned.
* With no refit on 512 generated positions per new size, the larger model found 596 of 596 immediate wins among 3,398 moves on 8×7 and 593 of 593 among 3,761 on 9×6. Zero false positives. The primary found 261 and 286 respectively. Neither score establishes whole-game competence.
* All 39 constituent tests concern friendly pieces. No opponent literal was necessary for these sufficient conditions. Opponent identity still matters to defence. The scrambled control applies a single random bijection to all 42 absolute cells but leaves action IDs unchanged. It disrupts both spatial order and key alignment. It nominated nothing. The result does not establish inability to invert arbitrary encodings.
* [Cold regression](concordance.py) reproduces the previous 67 versus 242 gains and all seven historical revisions from copies of the prior databases. The sixth revision wins 32 more than the damaged fifth and still misses 78 protected victories. The seventh exactly restores the fourth. The regression fails on any changed decision digest, membership mismatch, missing deletion evidence or disagreement in the mapping between old and new clauses.
* Every program trial links to native field reads, arithmetic and count records. Each acquired clause references its program and individual tests. Separate Core revisions preserve the selection and assessment. The reader rejects the stale pre-assessment pin and derives execution from the new one. It holds no production execution or promotion grant. The prior pin is a cross-store reference. Complete scoring histories, review data and the conventional verifier remain external. Scope enforcement beyond this fixed harness, hostile input handling and independent acceptance of the checker are open. No app-level packed executable is needed.

| Search | Prefix probes incl. refit | 64-row blocks | Review literal tests |
|---|---:|---:|---:|
| Primary | 58,960,848 | 3,786,780,131 | 22,237,409 |
| Variable prefix | 58,960,848 | 3,786,780,131 | 22,237,409 |
| Additional finalist search | 35,792,495 | 7,201,286,018 | 2,476,595 |
| Scrambled control | 56,865,206 | 2,588,847,163 | 13,426,931 |

From scratch the prefix plus finalist path costs 94,753,343 probes. The complete four runs cost 210,579,397 probes. The shared implementation deliberately reruns the prefix fit and charges it. The game generator visits 624,809 states across both scorers for 14,336 roots including old ones. The learned larger-review evaluator tests 68,142 literals against 115,796 for the primary on the new actions. These are membership tests, each of which can scan multiple facts. Probe counts exclude generation, arithmetic projections, graph I/O and independent assessment. [Work and storage](results/cost.json) times those Python stages separately. The archive log includes environment generation and driver timings. Graph size for the finalist is 225,280 bytes, with a 360,448-byte prefix parent. No lifetime saving or speed advantage over the supplied formula is established.

## 013–016 · Where authority ends

[Consumer results](results/consumers.json) · [Game assessment](independent.py) · [Controlled transfer](consumers.py)

**Threats.** Reuse the frozen address program, then fit new conditions from explicit opponent completion labels on the old training positions. This secondary task supplies stronger supervision than the main experiment. The verifier exchanges the side under assessment. It approves 13 clauses. They identify all 2,587 threat actions among 5,486 legal actions on the new roots, with zero errors. Simply swapping roles in the old computation also works. Neither procedure qualifies a strategic replacement.

**Defence.** A supplied static composition checks whether any current threat lies outside the selected column and whether the raised landing in that column would complete an enemy line. It uses current observations, never proposes a future board or runs a reply search at play time. An offline enumerator independently checks every reply. Among 360 positions without an immediate victory, the two methods agreed on all 987 actions. 186 positions had no safe move, including 132 with multiple current threats. 130 positions had just one safe move. Only 23 of those moves guarantee victory under the fixed continuation. Learning this composition itself, creating double threats, multi-move proofs and strategic preparation remain open.

**Numbers and tokens.** These are Learn-operated synthetic probes. The fresh model searches all programs. The inherited control exports the selected expression from the reopened game graph, cites its pin and fits new clauses. The raw and supplied controls use fixed identity and first-field subtraction. Selection fits use 1,024 cases and 512 review cases. The final refit uses the same 2,048 examples across arms, including the review cases exactly once. Single-program arms use the higher-budget mining procedure, so probe differences include both representation search and mining procedure. The supplied and inherited arms match in this respect. Every assessment is a laboratory shadow without statistical approval.

| Task | Raw | Fresh search | Inherited | Supplied subtraction |
|---|---:|---:|---:|---:|
| Numeric equality, unseen signed values | 600 | 600 | 1,024 | 1,024 |
| Synthetic token cue, longer histories | 420 | 512 | 512 | 512 |
| Same histories, cue moved two positions earlier | 420 | 352 | 352 | 352 |

The numeric task pairs a single absolute number with a key. It includes 512 new pairs and their sign reversals. Fresh search tied on the familiar range using a shortcut. Its new predictions were all negative. The inherited and supplied computations each needed 797 probes versus 89,065 fresh. The inherited rule requires (0, −1). Its second field subtracts the count of matches from a fixed zero, so on this one-row task it independently encodes equality. The first-field difference alone also suffices. No unique role for either operand is established. In the token task, absolute occurrence positions and token IDs are supplied with the prefix length. The learner found the token three positions back. Unseen lengths were 30–42 versus 8–19. There were 92 positives on 512 cases. Changing the relevant position to five back damaged prediction. Inherited and supplied fit each took 228,021 probes versus 24,585,019 fresh.

The original tactical learner received no language, number or opponent information. Cross-family utility from this one successful representation does not establish a transferable discovery policy. Independent Maths, Zero and natural QLM consumer trials remain open. There is no evidence here of benefit over a strong supplied representation.

## Reproduce

Use Python 3.12, Rust 1.88.0, the locked offline dependencies, the public Zero game source with the digest in prepare.sh and a sibling LEARN-INVENT-REPAIR-033-048 archive. Override PRIOR and GAME if necessary. Run `bash run.sh` here. In the full local archive set GAME to the included game.rs path in the archive root. A disposable workspace is printed on the first line. Recorded deterministic results and both geometry files are compared byte for byte. Time and storage are excluded. No private, championship or natural-language data is needed. The full local archive includes separate graph files, Rust workers, public endgames and logs. The generated HTML is a self-contained read-only projection. Use `python3 test_ui.py results/Geometry.html` with Playwright and an optional CHROME executable path to exercise all 39 challenges. The viewer needs no server and changes no databases.

For instance, from the archive root, `bin/addresses inspect graphs/deep.db` reconstructs the active experimental expression and proposal list from Core. The numerical arguments denote key (0) or the field whose values are counted for equality to the key (1–3). The selected expressions are separate graph nodes. The grant set is in [checks.json](results/checks.json) as an inspection copy. Prediction reads the decision edges from the pinned graph. The Rust executable and the consumer supply primitive semantics and observation selection. The checker remains external. The research worker trusts caller-declared scope and is unsuitable as an unrestricted execution gate. No production API has changed.

**Next discriminating test.** Freeze the two-stage procedure before any new observations. Vary which field supplies the query, change the coordinate system and include cases where alignment is unnecessary. Compare with an equally budgeted supplied translation, a full-budget run on only the simplest programs and a direct learner that has no experience. Score both local and shared authority. This separates the value of discovering a reference from the value of granting the right scope once found.
