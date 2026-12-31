# INVENT-002 · Can the learner build its own loop?

**Yes, within an enumerated three-instruction language.** On four product examples, a search over ordinary instruction graphs selected a conditional exit, decrement and accumulation linked by a backward edge. A second search used the reopened first program to build a different loop for powers. Neither run had a repeat instruction, a prescribed counter, a fixed update sequence or a supplied loop body.

This is a local research experiment. The search and interpreter live in the experimental Rust binary. Core 0.10.2 holds instructions, ordered successor edges, call edges, register operands, initial state, fuel, observations and revision ancestry. Learn 0.1.0 reopens pinned revisions. The separate engineering preview has no arithmetic synthesiser.

## What was given

Two signed inputs initialise R0 and R1. R2 holds the result. The worker can copy into a writable register, add or subtract a source in place, or test a register for zero. Sources include all writable registers, the two original inputs and, in the primary run, a literal one. Each update chooses its own successor. A test chooses two successors. Halt is a distinct target. Stopping is explicit, overflow or running out of fuel yields no answer. The budget is 96 transitions per invocation, including the separate 96-step limit on each child. Child work is counted in reported visits.

The search enumerates graphs with one through three instructions, reachable from the entry with some structural path to halt. First encounter in ordered breadth-first traversal canonicalises instruction labels. Each instruction receives its own operands. The acyclic control rejects every graph containing a cycle by transitive closure. Zero, one and multiple tests are permitted. Graph counts include separate initialisation choices. No task names enter the worker.

Program agreement is relative to **49 unlabelled inputs** in 0…6 × 0…6. The worker tests all lessons, requires an answer on every probe, groups by ordered probe answers and commits only on a single surviving signature. Within that signature it minimises probe visits with first enumeration order breaking ties. For multiple signatures it asks for the first point maximising separated signature pairs. The Python evaluator supplies labels and checks results independently. No fresh panel is used for selection. These are development regressions.

## Results

| Task and permission | Candidate programs | Fit lessons | Total on grid | Instruction visits during search |
|---|---:|---:|---:|---:|
| Product, acyclic | 261,174 | 0 | 0 | 753,831 |
| Product, at most two instructions | 5,544 | 0 | 0 | 96,276 |
| Product, no unit or flags | 459,486 | 0 | 0 | 14,467,506 |
| Product, unrestricted edges | 652,086 | 16 | 8 | 19,235,054 |
| Power, no parent offered | 1,304,172 | 0 | 0 | 38,711,662 |
| Power, unrelated acquired addition | 2,352,564 | 0 | 0 | 78,203,520 |
| Power, acquired product but zero initialisation only | 1,176,282 | 0 | 0 | 49,970,567 |
| Power, acquired product but acyclic caller | 1,103,100 | 0 | 0 | 8,269,455 |
| Power, acquired product and both initialisations | 2,352,564 | 8 | 4 | 101,401,274 |

The primary chain took 3,004,650 candidates and 120,636,328 instruction visits across its two searches. Counts include early exits, probe work and nested calls. They exclude comparator runs, graph construction, I/O and scoring. Equal candidate counts against unrelated addition did not give equal interpreter costs. This is evidence about reachability under a structural bound. It establishes no speed advantage.

### First generation

Lessons were (2,2)→4, (3,2)→6, (4,3)→12 and (5,4)→20. R2 starts at zero. The selected program is shown in instruction order.

    0   if R0 is zero go to halt, otherwise go to 1
    1   R0 ← R0 − 1              go to 2
    2   R2 ← R2 + R1             go to 0

After process exit, 256/256 pairs from 7…22 × 7…22 passed in 11,392 visits. Cutting successor (2,0) at execution time blocked 256/256 and left (0,9) intact. Reopening without the cut reproduced all answers, counts and the first trace. An invalid commit was refused. The cut is a runtime intervention on a fixed graph. No persistent edge edit is claimed.

For x=31 the loop takes 94 instructions. At x=32 the last exit test exceeds the bound. A negative first input can exhaust fuel. The opposite orientation can agree throughout the grid and differ outside it. This experiment does not identify an unbounded integer law.

### Removing the literal

With neither unit nor flags, there were zero fits. Enabling nonzero register flags as data while still forbidding literal one produced 3 → 2 → 1 grid signatures. The worker asked for (0,1) and (1,0). It chose to subtract the nonzero flag of R0. The branch makes that flag true wherever it is used. This recovered 256/256 on the same fresh panel. **Boolean encoding still supplies a unit.** Each pass examined 1,176,282 candidates. The harness repeats the last pass for commit. No claim of inventing constants.

### Second generation

Power lessons were (2,2)→4, (3,2)→9, (2,3)→8 and (3,3)→27. The experiment offers a generic instruction Rdst ← prior(source, Rdst) and initial R2 ∈ {0,1}. Selection chose one, switched the counter to R1 and wired the call back to the entry.

    0   if R1 is zero go to halt, otherwise go to 1
    1   R1 ← R1 − 1              go to 2
    2   R2 ← prior(R0, R2)       go to 0

The caller passed 24/24 pairs from 2…7 × 7…10 after reopening, with all 3,594 visits checked against the independent nested step count. Interrupting its call-site successor blocked 24/24. Reopening restored the exact trace. The original commit remained readable and a stale second commit failed. Unrelated addition was acquired separately from the complete 49-point addition grid.

### Permanent INVENT-001 regression

The earlier worker saw four labelled cases for x³ + xy with only multiplication promoted. The regression pins the complete expression tree for x(x² + y), including both calls to definition 1. It checks 100/100 pairs at 7…16 × 7…16 before and after withdrawing promotion. The already acquired expression still runs. Fresh search returns to zero matches and re-promotion restores the same content under a distinct revision.

## Reproduction and limits

Run `sh check.sh` here with Python 3.10+, Rust 1.88.0 and cached locked dependencies. Run `sh ../invent/check.sh` for the original chain. The browser page at [site/index.html](site/index.html) is self-contained. It replays the recorded INVENT-001 searches and interprets the saved expressions locally over the two input menus. It marks the blocked third stage as unreached. Optional `python3 browser.py` uses Playwright and Chromium. It verifies the three expressions for 100 pairs each, mobile and desktop controls and page width.

The machine CLI takes a repository path and JSON lines. See [regression.py](regression.py) for exact requests and [results/transition.json](results/transition.json) for pins and decisions. Step opcodes index the returned ops array. Successor indices are zero-based, with program length representing halt. Only the test has a second successor. Source indices 0…2 are writable registers, 3…4 are immutable inputs, 5 is the unit and 6…8 are nonzero flags. Trace rows give instruction, branch index, destination and post-step registers. Visits include child work. The trace shows the caller level.

The two-level limit, input and result registers, source vocabulary, conditional instruction, totality grid, fuel, parent availability, curriculum and experiment boundaries remain supplied. The unit and flag variants are separate arms. The polynomial demonstration uses the original INVENT-001 grammar. Discovering useful intermediate boundaries, expanding the language autonomously, choosing promotion and curriculum, and transferring beyond arithmetic remain open.
