# INVENT-010 · Learning where a correction applies in a variable graph

**The two learned port edits transferred, but their ordering keys were sufficient.**
The executable treatment and the strongest ordering control produced byte-identical
Core revision pins on every aligned and shifted batch. In this finite alphabet,
an edit's rank can be as informative as its executable wiring. This is negative
evidence for a distinct economic advantage from retaining executable transformations.

## Reproduce

Run `./run.sh` here with Rust 1.88, the pinned dependencies cached and Python
3.12. Set `CARGO_TARGET_DIR` to reuse compilation. The script tests the Rust
worker, constructs fresh temporary native repositories, opens both pins twice
in independent processes and byte-compares the retained JSON. It prints the
directory of full receipts, graphs and machine-dependent clocks. Repeated runs
need fresh work directories. No consumer, downloaded data or production source
change is required.

The executable is `../derive/src/bin/dynamic.rs` with modules under
`dynamic/`. It takes a repository path and one JSON object per input line.

* `fit` accepts `cases`, `policy`, `seed` and optional `prior` containing
  `path` and `pin`. The destination must be absent. A case supplies a domain,
  unique salt, groups of binary sites, ten input vectors and corresponding scalar
  answers. Each argument names an input column and unary chain length.
  The worker accepts no changed-site labels, desired wiring or hidden answers.
* `inspect` at a teaching pin returns the induced programs. `read` at either
  pin accepts an array of per-graph point panels and returns active and protected
  outputs, ordered site identities and native graph content identity.
* `worlds.py` generates and independently evaluates the fixtures. `check.py`
  is the complete request and verification example. All search, graph changes,
  program induction, decisions and execution are in Rust. Core ordered2 stores
  the native DAG and revision history. Learn reopens the pinned graph and the
  experimental interpreter compiles its rows. The target receipt references
  the teaching pin outside the target repository. Replay needs both repositories
  to reconstruct the decision, while execution needs only the target.

## A–F · From a single change to multiple shared edits

Each fixture has an active output and an initially identical protected
output sharing groups of sites. Both sum the site scores. Sites have ordered
arguments, variable unary paths and genuine shared operand occurrences. The
allocation salt permutes physical IDs. A site uses one of three domain laws.

| Fixture | Path step | Binary result |
|---|---|---|
| Arithmetic | 2x + 1 | 2a − b |
| Relation | rotate a nine-bit mask | compose two directed relations on three entities |
| Duel | add two modulo 13 | 2a + 1 on a win, a on a tie, −b − 1 on a loss |

These are synthetic adapters, including a one-turn score game. The domains
were constructed to share a latent structural correction. The operator,
additive reduction, available local rewires and six structural attributes are
supplied. No arbitrary graph grammar or independently observed game transfer
is claimed.

Teaching uses 20 arithmetic DAGs, 56–105 computational nodes each, 246 total
sites. Fresh discovery finds one correction per graph from aggregate labels.
Rust compares pre/post native references. It considers depth order, operand
fan-out on either side, first position and group size over two. It searches
conjunctions of signed attributes, excluding false positives, maximizing
uncovered support of at least three and then minimizing predicate length,
mask and value. Each program links native conditions to ordered relative source
ports and the changed occurrences to their origins. The learned programs were

* left input deeper and reused → bind ports [1, 0], ten positive examples
* right input deeper and reused → bind ports [1, 1], ten positive examples

Matches use graph identity and structure at decision time. For the first
time on transfer, the two edits must fire together on sites reading one
common deeper occurrence. Larger fixtures require the combination twice,
with two distinct shared inputs. The suite tests new combinations of a
fixed set of primitive edits, without inventing a new primitive. The combined
assignment is accepted only after the ten supplied labels match exactly.
Conflicting maps, zero applicable edits and more than four edits are rejected.

| Target | Sites | Nodes | Required edits | Execute | Order only | Both fresh indexes |
|---|---:|---:|---:|---:|---:|---:|
| Arithmetic | 24–31 | 206–260 | 2 | 8/8 | 8/8 | 8/8 each |
| Relation | 28–35 | 226–327 | 2 | 8/8 | 8/8 | 8/8 each |
| Duel | 36–43 | 327–387 | 2 | 8/8 | 8/8 | 8/8 each |
| Four edits | 48–55 | 421–531 | 4 | 8/8 | 8/8 | 8/8 each |
| Larger | 96–103 | 816–953 | 4 | 8/8 | 8/8 | 8/8 each |

Each complete score requires 32 held vectors. All four methods matched
1,280/1,280. Arithmetic inputs move from 1–32 to 33–96. On the other tasks
vectors are disjoint but the scalar ranges overlap. Reallocating every node
on the first eight graphs preserved each relative decision and all 256 outputs.
Unseen layouts vary group size, ordering, chain lengths and sharing. These
deterministic seeds are development fixtures, not a sealed confirmation.

## G–I · Protection, adverse evidence and scope

The transaction copies affected sites and groups and reconnects the active
root alone. Old revisions stay executable. The script checks protected site
identity, protected outputs, changed site counts and untouched pins on every
arm. For every accepted revision, the evaluator independently compares each
replaced occurrence and both ordered source references to the hidden edit map.
All four successful arms reached the same native pin on each aligned panel. Updating globally would break an identical protected reduction, so the
global control is analytically vetoed on all 24 two-edit tasks. Executing just
one rule and random equal-count editing each solved 0/24.

On the same first eight arithmetic graphs, points and salts, swapping which
edit is required at each site contradicted the proposed correction in 8/8.
Removing the shared operand from eight other relation problems gave 8/8
no-match decisions. Both learned arms withheld every change. Indexed fallback
recovered 16/16, with 16 extra binary calls on the reversed tasks and zero
extra on missing matches, plus a predicate scan. No persistent promotion
change is inferred. A shift invisible to the supplied lessons can escape
this check.

## J · Cost of acquiring and using the rules

Fresh search tries three local changes at each site, indexes the vector of
score differences on four lessons, and joins complementary signatures for
distinct-site pairs, triples and quads. All remaining rows must pass. The
compact control uses one projection row, which creates many collisions.
Both controls stop on the first fitting assignment. Order reads the same
learned conditions and priority keys but never loads the acquired source-port
instructions. It indexes the fixed primitive catalogue by these keys and tests
the complete positive tier together. This strong control retains the information
needed to reconstruct the same edits cheaply.

Lifetime totals include each arm's twenty initial discoveries followed by
the forty aligned transfers. The separate shift, relabel and ablation runs
are diagnostics. Counters distinguish operations with very different costs.

| Arm | Initial binary calls | Transfer calls | Total | Index entries | Probes | Segment bytes |
|---|---:|---:|---:|---:|---:|---:|
| Execute | 3,800 | 21,080 | 24,880 | 0 | 0 | 6,549,200 |
| Order | 3,800 | 21,080 | 24,880 | 0 | 0 | 6,549,200 |
| Fresh | 3,800 | 44,584 | 48,384 | 452,095 | 653,244 | 6,508,304 |
| Compact | 2,945 | 795,883 | 798,828 | 452,095 | 497,249 | 6,508,304 |

Calls include baseline, projection and residual checks. Both learned arms
also paid 114,798 induction comparisons and 3,992 predicate checks. Order
instantiated 112 extra primitive offers. All methods used 166,780 input
operations, 498,240 validation input operations and 67,260 validation site
calls. Held replay work is reported independently in each `cold` field.
Segment sizes exclude filesystem overhead. These counts do not price memory,
map comparisons, graph traversal or storage operations as binary calls.

For local timings run `python3 timing.py DIR1/timings.json DIR2/timings.json ...`.
Three repeated development runs gave median planning times of 24.78, 24.79,
95.82 and 66.46 ms in table order. Median total Rust fit times including
initial graph setup, prior opening, induction where applicable, verification
and publication were 499, 601, 609 and 569 ms. These are noisy fixed-order
wall clocks, excluding process launch, wire encoding and external assessment.
The large variations in graph publication preclude a latency claim. Fewer
site calls than fresh search on this distribution do not establish general
lifetime savings, especially against ordering alone.
