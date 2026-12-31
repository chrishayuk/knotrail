# INVENT-REPAIR-017–032 | Can experience select a repair?

[Protocol](PROTOCOL.md) · [Follow-up declaration](FOLLOWUP.md) · [Native Rust learner](../src/bin/strategy.rs) · [Machine receipts](results/) · [Previous study](../README.md)

**The learner selected intermediate proof expressions on 390 of 512 arithmetic inputs. Removing all three intermediate expressions changed those 390 decisions and left every success and every charged operation count unchanged.** Fresh expressions supplied by two rounds of rewriting offered substitutes.

There was a genuine expressivity gain elsewhere. With an acquired doubling helper, a three-node expression tree could express signed equality. Allowing a shared equality result gave the original operators the same capability. The distinction between a search limit and a representation limit depends on how we count shared uses.

## External contract and internal decisions

This is a local experimental binary in the existing research workspace. The alpha API is frozen. The pre-fit protocol was recorded at 060093d. The time-adjusted diagnostic and second endgame panel were specified separately at c534dd4 after the first results. The six-value and all-immediate-wins comparisons are additional diagnostics. The studies were run by Learn, without an independent external examiner. No private Arena or sealed language inputs were used.

The same greedy conditional tree search receives predecision discrete observations, an ordered set of allowed uses, and training measurements for each option. A protected fit removes any option with an observed forbidden loss in the current leaf. It splits on the equality test with greatest immediate increase in total score, to a maximum depth of four. Ties favour the first alternative or an unsplit leaf. An observed loss can change the next best plan. Unseen losses remain possible. The caller supplies primitives, observations, candidate generators, objectives, action budgets, lessons and intervention prices. No strategy labels or required proof positions were used. Full information on training options is expensive.

The selected predicate structure, inputs, ordered actions and arithmetic operation trees persist in native Core records. The training records include origin references, source pins or digests, and a receipt for externally reproducible input data. Revisions cite the earlier program through a Reconsiders edge. Every prediction process reopens the graph, checks the requested revision, and takes only observation vectors. The harness independently replays its tree and checks source references, origins and training receipt. Stale reads fail. Historical reconstruction reproduces the old decisions. Execution and promotion grants remain zero.

The graph contains the learned policy. The experimental consumer supplies the meaning of each attribute, terminal operation and action. Training data, counterfactual scores, detailed derivations and independent qualification reports are external evidence. Digests alone cannot establish complete cross-store ancestry. No production authority or fully automated repair pipeline is claimed.

## 017–024 | Which arithmetic alternatives deserve investigation?

[Arithmetic](results/arithmetic.json) · [Generator and scoring](algebra_study.py)

The study reopens the acquired four-step integer proof, renames its inputs and takes all five expressions. It also expands the left side by all supplied primitive moves to depth two, deduplicating syntax. The frozen checker independently validates every derivation. There are 38 fresh expressions and 40 in the union. Prices, fuel, signs, zero flags, operand bit lengths and pairwise cancellation indicators are visible. In particular, cancellation is a supplied observation. The learner chooses an empty plan, one use, or a pair tried in order on refusal. It receives no indication that the middle of a proof should be preferred.

The objective awards 32 per correct defined result and charges one or eight per unit of fuel. Refusals cost the work spent, capped by available fuel. The budget is three through eight binary operations. The sample overrepresents cancellation and near-cancellation. Train, review and test use 256, 128 and 512 disjoint operand tuples. The 512 cases are reused across interventions and machine variants.

| Same 512 inputs | Added | Lost | Net score | Teaching plan fuel |
|---|---:|---:|---:|---:|
| Original expression | 0 | 0 | −2,780 | — |
| Fixed plan chosen on training | 125 | 0 | −1,150 | 1,353,272 |
| Prior proof endpoints alone | 49 | 8 | −717 | 2,959 |
| All proof positions | 158 | 8 | 2,466 | 20,247 |
| Fresh depth two | 156 | 6 | 2,638 | 1,213,682 |
| Full vocabulary | 156 | 6 | 2,638 | 1,353,272 |
| Full minus strict proof interiors | 156 | 6 | 2,638 | 1,155,854 |
| Remove supplied pairwise comparisons | 161 | 7 | 1,630 | 1,353,272 |
| No observed-loss restriction | 143 | 18 | 3,765 | 1,353,272 |
| Fixed remembered third step then original | 169 | 0 | −39 | Prior knowledge |

The original served 79. Full selection served 229 and declined 96. It never chose a second attempt or retained the incumbent in its plan. Its first test detects whether the last two inputs cancel. Flipping the quoted price changed no decisions. Conditional selection happened, but conditional retry ordering and a price response were not demonstrated by this fit. The constant learned pair did preserve the incumbent on this set. The depth-two control and the interior withdrawal each changed 390 plans but matched every worked case and fuel charge. The controls compare functional alternatives in this grammar. They do not establish that a general executable transformation reduces to an identifier.

## 025–028 | Feedback, revision and the moving baseline

Charging two units for a multiply made the old expression cost nine units on a success. No old success remained within the original cap. The 149 new answers and zero losses on this arm cannot establish preservation. The review stream had no disqualifying example. Reopening the second revision gave the same choices.

The declared follow-up added three fuel units on that machine. The incumbent could now answer 58 cases. The first policy gained 174 and lost five. One disqualifying review case, index 112, was added to the teaching data. The revised policy changed 66 plans, answered eleven additional inputs and lost none relative to its predecessor. It still lost five relative to the original. Net score fell from −673 to −962. On the original execution semantics the revision gained twelve relative to its predecessor, retaining the same six incumbent losses. Neither revision qualifies under the external zero-loss contract. All review labels came from the separate 128 cases.

A compound substitution changed what the original operand slots meant. The original fit gained 51 and lost four against 33 incumbent successes. The caller supplied the substitution and used the same external features. This is a small negative transfer control.

## Six values | Separate one-parent choices

[Results](results/values.json) · [Definitions](dimensions.py)

Six additional fits used identical offers on another seed. A new term must be reachable in a single verified rewrite. A fixed comparison picks the best training action for each objective. Hindsight can select per input. The score unit is cases except for economics.

| Objective | Fixed | Learned | Hindsight |
|---|---:|---:|---:|
| Execute within budget | 254 | 263 | 267 |
| Failed parent enables a successful next rewrite when the original fails | 120 | 136 | 183 |
| One rewrite proves the requested destination | 191 | 447 | 512 |
| Restore a failed original | 175 | 181 | 183 |
| Replace a withdrawn successful term with another | 91 | 89 | 101 |
| Reward less operation cost | 1,887 | 3,777 | 4,861 |

Eight target identities recur in the explanation task. The request index is visible. This can reward learning a lookup. The test supplies a replacement identity for the resilience task. None of these scores establishes that Learn can predict the value of retaining unfamiliar knowledge indefinitely. No combined six-objective policy was fitted.

## 029 | When an executable helper changes access

[Maths evidence](results/maths.json) · [Independent size control](inheritance.py)

The frozen INVENT-001 producer on a fresh graph again finds zero matches without doubling and eight after promotion. Withdrawing and restoring promotion reproduces zero and eight. The installed signed comparison remains correct on all 289 new pairs throughout. This reuses the UNIFY-011 design. The Maths retention experiment UNIFY-012 motivates keeping inactive alternatives, especially when contexts reverse. Its 32 histories were not part of this fit.

A separate exact enumeration of straight expressions over addition, subtraction, equality and atoms x,y,0,1 merges only equal response vectors at the same size. No tree through three binary nodes represents the four signed lessons. Changing ordering cannot change that empty set. At four nodes the first match on those lessons subtracts equality with the negative operand from ordinary equality. It fails 17 of 25 wider inputs. Expanding the evidence to all 25 pairs also finds a size-four answer expressing signed equality. The frozen producer's conditional family is outside this independent straight-expression check.

Both an executable doubling parent and sharing one computed equality bit at two uses allow the target within three charged graph operations. The latter uses equality, addition of the bit to itself and subtraction of one. The assumed cost of sharing and how previously acquired programs are charged decide whether inheritance expands access. The direct DAG is a supplied constructive control.

## 030 | Competitive failures with fixed inference

[Endgame results](results/game.json) · [Offline generator](endgames.rs) · [Independent checker and consumer](consumers.py)

These are generated Connect Four positions using Zero's public rules. The population is intentionally narrow. Random legal nonterminal play leaves six empty cells, at least two legal moves and no earlier terminal position. Duplicates and horizontal reflections are excluded. The offline generator computes exact minimax teacher preferences and the outcome of each root action against every opponent response, with subsequent friendly moves following a fixed centre-first priority. The independent evaluator replays the move sequences and solves the endings again using lists of columns. Both agree on all root actions of all 3,072 positions. The generator recorded 3,920 attempted roots and 133,804 recursive scoring visits.

The incumbent learns from 512 teaching roots. Ordinary additional training refits the same type of predictor on 1,024 roots. The repair uses 512 additional roots with the incumbent fixed. Its observed-gain score compares forced wins. Unavailable repairs fall back to the incumbent. Tree prediction uses current features only, without querying the teacher or looking ahead. Guarantees below are for this specific continuation. They are not Arena win rates.

| First 1,024 evaluation roots | New guaranteed wins | Lost guaranteed wins | Total |
|---|---:|---:|---:|
| Incumbent | 0 | 0 | 735 |
| Ordinary additional training | 21 | 49 | 707 |
| Teacher agreement repair | 26 | 44 | 717 |
| Incremental win repair | 23 | 28 | 730 |
| Protect all observed wins | 8 | 21 | 722 |

The protected intervention gained fourteen without a loss in fitting. It fails qualification here.

The follow-up gave the learner the ternary contents of all four-cell alignments around legal landing positions. A positive path test can certify that the selected column completes four friendly stones. Only those leaf actions are allowed by the separate verifier. This uses supplied geometry and an externally chosen sufficient condition. The learner selected three alignments that meet the condition and a fourth rule with no such justification. The verifier makes no strategic search. No game tree or scoring table goes to the prediction worker.

| Additional 1,024 fresh roots | New guaranteed wins | Lost guaranteed wins | Total |
|---|---:|---:|---:|
| Incumbent | 0 | 0 | 688 |
| Ordinary additional training | 24 | 44 | 668 |
| Raw board protected repair | 14 | 21 | 681 |
| Geometry-aware repair | 36 | 4 | 720 |
| Same repair with structural check | 26 | 0 | 714 |
| All immediate winning alignments | 160 | 0 | 848 |

The verified arm issued 82 permissions, changed 60 choices and gained 26 forced wins. The simple post hoc all-line control uses the same supplied feature family. Each permitted move was independently checked for an immediate terminal win. A hindsight root selector under the same continuation could reach 856. The learned correction provides no advantage over the direct tactical test. None of these runs evaluates the actual frozen Zero Direct models, competitive opponents, strategic wins beyond immediate tactics or independent consumer replication.

## 031 | Prediction repair

[Lexical scores](results/lexical.json)

On the exposed 800-prefix opaque QLM exchange, use the same ordered source slots and seven supplied attributes per offer. Missing proposals are distinct. Equal mixture is the incumbent. Eight stories provide 320 teaching events, and four separate stories provide 160 checks. The check labels are read after all cold plans have been chosen. The protected fit gained twelve and lost zero during teaching. It gained two and lost three on the check. Unrestricted selection gained two and lost five. The protected constant withheld every change. The available alternatives included 41 possible repairs in hindsight. This is a failed one-step development test. It supplies no generation or independent language claim.

## 032 | Cost and remaining work

[Phase and process timings](results/timing.json) · [Replay checksums](deterministic.json)

There are 1,601 plans in the full arithmetic fit, including an empty plan. The 256 teaching rows charge 409,856 plan assessments and 1,353,272 simulated fuel units, including refusals. Tree induction visited 30,281,314 score cells. Deployment on the ordinary 512 cases used 1,649 condition tests and 987 fuel units. The 41-plan single-attempt fit used 23,213 teaching fuel and yielded 2,466 net against 2,638. Attempts in the simulated ledger are charged per plan even when cached for offline scoring. The numbers do not translate CPU time, storage, utility, and evidence into a common currency. The timing files include setup inside each study and process overhead. Offline generation, compilation and the historical acquisition of the source lemma are separate. Machine load varied substantially. No lifetime break-even has been established.

The next useful test would require a teacher correction without a direct immediate-win certificate and would compare against the strongest supplied tactic at equal online cost. For arithmetic it would require useful outcomes unique to an acquired proof step after equally affordable fresh rewrites and sharing have been exhausted. Independent consumer qualification, particularly Arena, actual language generation and complete lifetime economics remain open. No release, upstream integration or promotion.

## Reproduction

Run `bash run.sh` here using Python 3.12 and the offline Rust 1.88 toolchain. The local study uses the previous frozen INVENT and EXPLAIN inputs, Zero game.rs checked against the pinned source hash, and only the three opaque development JSONL files in the original QLM fixture with its SHA256SUMS. Set INVENT to the signed producer executable path, EXPLAIN to the earlier graph archive, GAME to the rules source, and LEX to the authorized fixture directory if relocated. The local archive includes a replay script. All fitted databases are disposable copies in a fresh temporary directory. No outside consumer repository is written. Keep any external fixtures local. Record timings separately from deterministic outcome checks.
