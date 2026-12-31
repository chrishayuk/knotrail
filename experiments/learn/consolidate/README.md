# LEARN-CONSOLIDATE-001/1

A local, bounded research policy for the INVENT-001 expression graph. Use a
private copy of a trusted model with a single writer. The only learner inputs
are the graph, prior workload and a user-supplied reuse horizon. The study
uses no held examples for planning. No release or general equivalence claim.

From experiments/learn/consolidate run

```sh
export CARGO_TARGET_DIR=$(mktemp -d)
cargo +1.88.0 build --manifest-path ../derive/Cargo.toml --release --locked --offline --bin invent --bin consolidate
python3 check.py "$CARGO_TARGET_DIR/release/invent" "$CARGO_TARGET_DIR/release/consolidate"
```

The black-box test creates a temporary model. Every call uses a new process.
The recorded run is in results.json. Timing and file sizes are machine-dependent.
The unchanged INVENT-001 worker is used for acquisition and independent cold
reads. The source of the policy is ../derive/src/bin/consolidate.rs. Both
workers import the same search and execution modules.

## Contract

Run `consolidate PATH`. Each line is one JSON object and receives one reply.
For example, replace PIN with the current head of the invent branch.

```json
{"pin":"PIN","history":[{"id":3,"inputs":[[16,3],[17,4]]},{"id":4,"inputs":[[8,2]]}],"horizon":100000,"commit":false}
```

Usage rows are development inputs in execution order. Multiplicities matter.
Horizon is a count of future repeats of the **entire block** from 1 to
1,000,000. Supply 1–4,096 nonempty history entries with at most 65,536 input
pairs total. The selected target can have at most 512 distinct input pairs.
No operator, output, candidate list, target definition or evaluation panel is
provided. Invalid requests return an error. Both preview and write require
the current head. Keep the original pin for independent read or prediction.

A successful response includes parent, pin, content, target, eligible,
rounds, would_adopt, adopted, decision, cost and forecast. In preview pin
remains the original. A repaying trial includes candidate_pin and
candidate_content. Only commit=true publishes a repaying trial to the
private branch. A preview candidate is in memory only. The original pin
remains readable after publication. Restoring a working head requires
the pristine copy. This worker has no implicit rollback or branch switch.

## Fixed decision rule

1. Use the busiest requested definition by total interpreter visits, including
   descendant work, with lower ID first on ties. Called-only ancestors do
   not compete separately. Every stored lesson is replayed during open and
   audited again. Prior history is evaluated by the original interpreter.
2. Search with no acquired ingredients, then each earlier promoted ID in
   order, then the first up to three together if at least two exist. These
   offers affect discovery only. For each depth from 1 to 3 enumerate
   straight expressions up to that many binary operations, plus original
   atoms and simple conditionals. A final depth-zero pass includes bounded
   repetition and guards. Repeated work across passes is charged. Skip the
   remaining sweep once even one visit per candidate in the next pass plus
   prior expenditure would consume the entire projected baseline.
   Actual pass costs may overshoot that lower bound.
3. Use original search order and the first total candidate only when all
   total fits on stored target lessons agree on unique usage inputs. A
   refusal on any target pool input prevents that proposal from being a
   total fit. Deduplicate repeated proposals by expanded body and ordered
   direct dependencies. No graph definitions are merged. The static call
   depth counts nested definition boundaries in the expression, distinct
   from search depth, dynamic calls and visits.
4. Re-evaluate every stored lesson of every definition and the entire
   history under speculative substitution. Any changed answer, changed
   refusal or failed lesson vetoes it. Require a strict aggregate workload
   saving. Select the first candidate whose projected saving covers all
   planning visits so far plus the native validation replay. This is a
   fixed first-repaying heuristic. It cannot guarantee an optimal rewrite.
5. Emit a fresh body into Core via the original emitter. Redirect only the
   selected definition's body edge, with no change to definition ID,
   incoming uses, promotion or evidence. Old body nodes remain in storage.
   Reopen the speculative revision, recompile and requalify, check evidence
   and grants, expanded bodies, all usage answers and per-ID work before
   publishing. Old commits remain independent. This verifies finite
   behaviour. Missing cases, downstream acquisition and future revision
   equivalence require separate tests.

## Cost and interpretation

`planning_visits` is the sum of the cost fields. It includes the original
library replay (cost inferred from the second identical replay), explicit
evidence audit, original usage, all search visits including rejected passes,
all speculative evidence and usage visits, and the successful native trial
requalification and usage. The native library pass is charged at the
matching speculative count. The search reports candidate attempts, lesson
checks, total and partial fits, distinct response signatures and actual
chosen dependencies. Graph compilation, expression construction, memory,
I/O and clock time are not interchangeable with interpreter visits.
`elapsed_us` spans the complete plan including file opening and closing,
excluding JSON transport. Open, search, native trial and optional publish
wall times are reported separately. File sizes cover the main database,
and segment bytes cover the trial segment only.

The forecast compares horizon times original workload to planning visits
plus horizon times the selected workload. A preview forecasts the proposed
adoption. A rejected run still charges planning. Each invocation stands
alone, so a separately requested preview or previous failed sweep incurs its
own additional expense. The forecast assumes a stationary usage pattern.
The worker neither learns that horizon nor observes future inputs.

## Synthetic verification

Four definitions were acquired with the original worker on 49 lessons
each. The third used an acquired power to evaluate a cube plus a second
operand. The fourth called the third. With multiplication ineligible, the
policy spent 236,652 candidate attempts without adopting. With it available,
horizon one triggered no search. At horizon 2,207 the cheaper proposal was
rejected and the entire sweep cost 15,229,545 visits. At 2,208 it repaid.
Preview and publication at horizon 100,000 chose the same revision.

The successful plan examined 619,848 candidates and consumed 12,984,908
visits. The 51-use workload fell from 16,990 to 11,109 visits. Cold
reopening preserved all 35 additional answers for each of the four
definitions, with visits falling from 7,315 to 4,725 on the selected
definition and 7,490 to 4,900 on its dependent. A fifth newly acquired
definition passed the same 35 additional cases. The test also verifies
stale-pin and invalid input refusals. This deliberately favourable example
establishes operation of the policy and its cost, without estimating
general savings.
