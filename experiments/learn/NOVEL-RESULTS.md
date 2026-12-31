# Can promotion help acquire a genuinely new computation?

**Yes within the tested grammar, with an important qualification.** Contextual search reached 14,400 of 14,400 unseen extensions when two parents were selected using four examples. Running the primitives directly in that order gave identical results. A complete index of possible prefixes also succeeded, and a direct join using that index was about ten times faster on this small problem. The experiment establishes a way to order discovery. It does not establish a unique benefit from computational inheritance.

The [protocol](NOVEL.md) separates primary comparisons, development-selected settings and follow-ups. All changes live in the unpublished research package. The synthetic tests run without Zero, QLM or other external sources.

## 029–030 · One thousand different answers to learn

Each world supplies 16 permutations on 32 symbols. A complete truth-table check rejects any equality among the 16 primitives, 256 ordered pairs and 4,096 triples. A learner first acquires 100 pair programs, searching to the first certificate. Nine rounds each ask for 100 new triples with previously acquired prefixes. Every one of the 1,000 target functions per history is different. A fitted pair can be used nine times. Triple programs are retained and retested but the grammar has no operation accepting triples as parents. This is a staged test of reuse in a finite grammar. The learner does not invent the grammar or continuously increase its depth.

The learner sees 16 teaching inputs and final labels. No intermediate answer is provided. The remaining 16 inputs qualify each acquisition separately. Afterward the audit retests every fitted program on all 32 inputs. Development uses seeds 65–80. Confirmation uses fresh seeds 81–96. The 1,600 initial pairs all passed on each panel. Below, denominators include **only the 14,400 new triples** on confirmation.

For each possible outer operation, invert that operation on the probe labels. This generates possible two-map outputs. The [selector](src/bin/novel/promotion.rs) ranks each eligible prior by its best number of matching coordinates with any one request and breaks ties by recency. It discards the outer identity. The [learner](src/bin/novel.rs) cycles through promoted parents using a common shuffled order of outer operations. It fills leftover trials in seeded flat order without retesting proposed triples. A lucky guess can pass only if all teaching and held cases agree.

| Search | Correct | Trials | Winners calling a prior | Median CPU ms |
|---|---:|---:|---:|---:|
| Fresh, cap 48 | 170 | 687,321 | 0 | 4.65 |
| Recent 16 | 423 | 681,532 | 423 | 5.26 |
| Match final answers directly, 2 probes / 16 parents | 411 | 681,567 | 411 | — |
| Context, 2 / 16, primary | 2,689 | 610,852 | 2,689 | 35.25 |
| Context, 4 / 2, selected on development | 14,400 | 228,599 | 14,400 | 42.34 |
| Same order, 4 / 2, no prior calls | 14,400 | 228,599 | 0 | 42.01 |
| Index every possible pair, 4 / 2 | 14,400 | 228,625 | 0 | 49.05 |
| Fresh, uncapped first certificate | 14,400 | 29,497,849 | 0 | 50.91 |
| Complete index, direct join | 14,400 | 14,438 | 0 | 4.42 |

All except the final two arms allow 48 extension trials. The primary configuration achieved 18.67%. The four-probe, two-parent configuration was selected after examining the development grid, before confirmation. Both configurations exactly reproduced their success sequence and work counts when executable links were removed but proposal order and program descriptions were retained. Pair execution is two primitive applications in either form. An index over all possible pairs also reproduced both success sequences without consulting the learned bank. Total calls and acquisition cost are in [the scientific receipts](reports/novel/science.json).

## 029, 031 and 032 · What breaks?

* **Unfamiliar vocabulary.** A new world with disjoint primitive identities excludes the old bank. Across 1,600 further tasks the primary policy and fresh search both scored 17. Tests assert identical results and zero promotions. This is an eligibility control.
* **Familiar primitives, unseen prefix.** All primitives had appeared, but none of the needed pairs had been acquired. The primary scored 0/1,600. The selected setting scored 4/1,600, all by fallback, against 22/1,600 fresh and 1,600/1,600 with the complete four-probe index. A confident but irrelevant shortlist can use up the search budget.
* **Changed meanings.** Rebind every primitive under a new revision. At 2 / 16 the rebuilt index scored 300/1,600. A diagnostic querying the old index but executing with new semantics scored 41. At 4 / 2 rebuilding scored 1,600. Ordinary queries refuse a revision mismatch. These are controlled synthetic rebindings, without a general policy for deciding when to requalify.
* **Misleading context.** Shift the first one or two probe answers by one symbol only for ranking. At 2 / 16, correct counts fall from 2,689 to 634 and 401. Teaching and held answers stay intact. These tests measure misdirection during discovery rather than corrupting the acceptance test.

## 033 · Promotion width competes with search depth

| Teaching probes | 1 parent | 2 | 4 | 8 | 16 | 32 | 64 | 100 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 478 | 823 | 1,120 | 1,122 | 1,065 | 1,067 | 835 | 835 |
| 2 | 7,273 | 11,469 | 10,705 | 5,478 | 2,689 | 1,783 | 846 | 846 |
| 4 | 14,387 | 14,400 | 10,906 | 5,479 | 2,689 | 1,790 | 846 | 846 |

All zero-parent cells got 170. Two parents permit all 16 outer operations for both, leaving up to 16 fallback trials. With 16 parents each gets only three outer trials. With 64 or 100 parents even a single round exceeds the cap. The best observed width depends on evidence, ordering and budget. The browser explorer replays all 54 cells. It does not infer results between measured settings.

## 034 · Finding an old program as the archive grows

Each retained item is a distinct five-operation program. The test verifies uniqueness on all inputs and exact top-16 parity against an independent scan. One query asks for a single known program's signal. Recovery means membership in the shortlist, not acquisition. There are 128 evenly spaced queries with repeated IDs at size 100.

| Retained | Found with 2 probes | Found with 4 | 4-probe build ms | 4-probe lookup µs | Peak process MiB |
|---:|---:|---:|---:|---:|---:|
| 100 | 128 | 128 | 0.077 | 0.53 | 2.36 |
| 1,000 | 128 | 128 | 0.742 | 0.90 | 3.14 |
| 10,000 | 128 | 128 | 9.18 | 0.92 | 9.28 |
| 100,000 | 19 | 128 | 176.76 | 1.19 | 52.61 |

Core Postings stores every nonempty subset of a signal. With four probes that is 15 entries per program and 1.5 million postings at 100,000. For each tier, only the newest K owners per matching bucket are needed because every later owner already has K equally good or better predecessors in that list. This bounds the number of owners retrieved at fixed query count and width. It does not bound memory, tree traversal or work as probe width increases. Two probes built in 19.17 ms at 100,000, used 9.28 MiB peak and queried in 0.24 µs, but often lost the right answer. Forcing identical keys reduced recovery to 1/128. The table uses three process medians, each averaging 4,096 warm lookups. It excludes composing the inverse requests and subsequent trials. No extrapolation to millions.

## 035 · Economics and the stronger control

[Timing samples](reports/novel/timing.json) are from one arm64 Mac, offline Rust 1.88 release. CPU medians above are whole processes across 16 histories, with eight balanced order rotations. All arms pay for the same 202,949 initial candidate trials, generation, archive, index and inverse construction when used, lookup, search, candidate execution and disposal. Qualification and full truth-table audits run separately. The trial column excludes startup and index operations. The primary selector inspected 1,507,969 posting owners. Four probes and two parents inspected 250,263.

A diagnostic keeps the outer identity and joins its inverse answers directly to all 256 pair signatures. This uses extra structural knowledge. To isolate the role of history, we gave the learned and complete banks the **same** direct join on new seeds 97–112. Both verify proposals and fall back to uncapped search. All 14,400 extensions passed in every row. These [timings](reports/novel/join-timing.json) amortise startup across repeated batches and should only be compared within this follow-up.

| Required prefixes missing from learned bank | Learned trials | Complete trials | Learned CPU ms | Complete CPU ms |
|---:|---:|---:|---:|---:|
| 0% | 14,409 | 14,431 | 4.48 | 3.32 |
| 1% | 315,090 | 14,431 | 4.43 | 2.92 |
| 5% | 1,482,972 | 14,431 | 7.49 | 3.33 |
| 10% | 2,949,459 | 14,430 | 10.06 | 3.36 |
| 50% | 14,598,481 | 14,436 | 33.17 | 4.07 |
| 100% | 29,354,756 | 14,444 | 61.32 | 4.40 |

The learned index has 100 entries per seed versus 256. The complete index won all eight matched CPU comparisons at each missing fraction. Calling the learned prefix adds a source lookup. Tiny differences between rows are machine-dependent. The large fallback cost is visible in [deterministic work](reports/novel/join.json). This small enumerated grammar makes the complete index unusually affordable.

## 036 · Can the same selector improve Zero and QLM?

**No replicated benefit.** The [adapter](transfer.py) replayed frozen Zero XI lattices and regenerated the exact archived ARCH-009 QLM score rows from a private copy of the ARCH-008 C-2 checkpoint. All source digests matched. The frozen grid required 714,107,659 QLM inspections. The selector received only signs on four early observations, compared all eight parents and nominated two. Its ordered outputs matched independent full scoring. Qualification used separate later rows, with an untouched tail scored afterward. These are archival, per-opportunity comparisons. No historical learner was advanced or migrated.

| Rule | Zero first pp | Zero second pp | QLM original bits/target | QLM confirmation bits/target |
|---|---:|---:|---:|---:|
| Positive count | +0.052 | +0.052 | −0.04221 | −0.03621 |
| First two | −0.078 | +0.859 | +0.01540 | +0.01682 |
| Last two | −0.365 | +0.443 | −0.04221 | −0.03621 |
| Gain magnitude | +0.104 | +0.443 | −0.03441 | −0.03621 |
| Uniform pair expectation | −0.503 | +0.216 | −0.01266 | −0.01371 |
| Assess all eight | −1.432 | −0.078 | −0.01007 | −0.01306 |

Higher is better within a domain. Zero's two groups of 60 offers each have 960 tail pairs. Context added 35 and 36 guaranteed wins but lost 39 and 38 on separate audits. The QLM tails contain 13,061 and 10,826 targets. All eight QLM weights mix the same fourth-address distribution into the same base with nonnegative coefficients. At any one target the direction of movement is shared. Magnitudes varied in 197/200 stories, yet positive counts tied in all 200. Reverse-slot tie breaking therefore selected the last pair. Guarding preserves strict winners by construction. A post hoc comparison to each row's median still lost 0.03581 and 0.03621 bits per target. See [all controls and choices](reports/novel/transfer.json). Neither domain establishes a reusable selection policy from this test.

## Reproduce

From this directory with cached dependencies, Rust 1.88 and Python 3.10+ on a POSIX machine, run the following.

```sh
cargo +1.88.0 test --release --locked --offline
./check-novel.sh
mkdir -p target
python3 -B budget.py target/budget.html
```

Create the output directory first if using an external Cargo target. To include the derived consumer fixture, pass its path to `check-novel.sh`. For a complete regeneration from the original Zero and archived Learn repositories, run `python3 -B transfer.py target/transfer.gz --rebuild /path/to/source-root` and compare stdout with the transfer report. The archive contains the reduced per-opportunity measurements, not training corpora. The optional timing commands are `python3 -B novel.py --time target/timing.json` and `python3 -B join.py --time target/join-timing.json`. Set a private Cargo target directory for clean historical builds. No timing threshold gates correctness.
