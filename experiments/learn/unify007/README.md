# LEARN-UNIFY-007 · Can an acquired comparison guide an edit?

This is a development experiment on 180 synthetic tasks. An acquired comparison can feed an authority decision by reference and the selected edit can execute on unfamiliar source IDs. A supplied comparator reproduces every estimate and decision. The strongest observed selector in this comparison uses the original observations.

| First proposal passing all 49 checks | Arithmetic | Sets | Relations | Total |
|---|---:|---:|---:|---:|
| Pooled positive maximum with tie abstention | 0 | 0 | 0 | 0 |
| One constant action, best in hindsight | 16 | 16 | 16 | 48 |
| Uniform expected | 12 | 12 | 12 | 36 |
| Three raw error counts | 33 | 22 | 28 | 83 |
| Acquired strict comparisons on those counts | 35 | 23 | 38 | 96 |
| Direct comparisons on those counts | 35 | 23 | 38 | 96 |
| Supplied cue alone | 48 | 48 | 48 | 144 |
| All six original observations | 50 | 50 | 48 | 148 |
| Hindsight ceiling | 60 | 60 | 60 | 180 |

Each column fits on the other two domains. Each event is a separate group with five offers. The single action quota is an upper bound. Pooled abstains throughout, raw error counts grant 137 times and all six observations grant 179 times. No action or failed action earns zero. Training pays for all five arms with success labels 1 and 0. The original authority rule selects zero, one or two coordinates by leaving out each teaching group, estimates mean success and abstains on unsupported, tied or conflicting selections. The target of this comparison is an edit passing the given examples, with no safety claim about unobserved inputs.

The synthetic generator makes a cue useful four times in five. The three other coordinates used here count baseline errors when consecutive operand pairs have equal values. The learner sees no test label during prediction. The generator and transformations are shared across domains. This is a test of transfer across supplied operations and observation distributions, with familiar edit types. The same exposed tasks inform several controls.

## What executed

1. The independent INVENT search acquired nonnegative decrement, then bounded subtraction by repetition. Removing discovery access to both gave 0 matches in 36,020 straight and conditional attempts at strict comparison. Enabling only the latter gave 22 matches in 84,292 attempts with one signature on the supplied 13 by 13 grid. The curriculum, hypothesis language, variable bindings to the six ordered count pairs and strict comparison labels were supplied. This reproduces the UNIFY-006 dependency observation in a new history.
2. The new Rust reference executable stores ordered literal occurrences, producer references, separate results and each consumer use as native Core rows. Every cold read checks the original INVENT pin and lessons, executes results and recomputes the existing authority fit from the graph. The query and fit populations are separate. Compared with the original frozen authority worker receiving directly computed flags, all three fitted score tables and 180 complete event responses agree.
3. The harness passes the chosen opaque arm to the learned transform library via its public bind operation. The Rust worker binds new ordered reference IDs. An independent evaluator checks the proposed wiring against the original 49 examples, then scores passing bindings on 64 out-of-range examples per task. All 96 passing proposals scored 6,144/6,144 together. The other 84 proposals failed qualification. No test correction was promoted. Binding and scoring are connected by an external harness, with separate stores for the two workers. The complete feedback loop remains open.
4. Withdrawing definition 2 from prediction interrupts all 180 joined decisions. A separate scope tests an equal-valued redirect, a disabled use with a surviving sibling, a changed decision, exact content restoration at a new pin, an independent call surviving the cut, an out-of-range repeat and a genuine zero. The original producer pin stays executable.

Search charges for the four enumerations, including the negative control, are in results.json. They total 4,679,884 term visits. The three folds together require 47,760 teaching and 23,880 prediction visits for one pass over calls. The 180 selected proposals account for 8,820 expression evaluations at 49 each. Full outcome diagnostics alone require 44,100 evaluations over 900 offers. Fold reuse, source acquisition, repeat reads, compilation, lesson checks, authority fitting, storage, binding and audit work are separate. These counts use different units and do not imply savings.

## Frozen experimental interface

Use trusted disposable INVENT-001 graph copies with the reference binary and the path as its sole argument. Send one JSON object per line. The first fit starts a separate reference branch at a supplied original revision. Updates require the current reference head. Use one fit per copy. Retain the original invent branch for the original worker.

* fit requires pin, mode (context or pooled), calls and rows. A call has an integer id, a 1-based definition and two ordered signed inputs. Each row has nonempty strings group, event, arm, pin, permission and offer, numeric base and gain, and refs containing call IDs in port order. The row pin names the consumer scope. No raw attributes are accepted.
* predict requires the fit pin as pin, fresh calls and rows without gain. A batch permits 1–16,384 calls and 1–16,384 rows, with 1–12 references per row. Calls have split-local IDs. Each call is evaluated once per reconstruction even when unreferenced. Each has checked signed arithmetic, 128 repetitions per repeat and 100,000 term visits.
* edit takes pin, zero-based row and port, and result as a query-local ID or null to withdraw one use. A refused call or withdrawn use withholds its entire event. Missing IDs are errors. Training cannot contain missing results.
* read takes pin and optionally cut with a 1-based definition ID to interrupt prediction after intact requalification. The diagnostic never publishes. Exact replay uses the stored evidence, deterministic code and unchanged interpretation of the supplied permissions. An unrestricted client can still read original pins. Group disjointness concerns declared groups only.

Rebuild with the matching INVENT-009 transform source alongside these binaries. Run the transform check first to create the development JSONL files. With BIN pointing to the four binaries and PYTHONPATH to invent009, run `python3 -B replay.py PATH_TO_DEVELOPMENT_FILES | cmp - results.json`. Assertions must be enabled. The research package includes a combined replay script.
