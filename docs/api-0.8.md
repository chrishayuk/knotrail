# Proposed API for v0.8

**A proposal. Nothing here is built, and nothing breaks before it is agreed.** It covers `compute` and `ordered2`, and says what happens to the modules around them. The last section lists the decisions to make.

v0.8 should be a small engine whose parts have one way to do each thing. So this proposal mostly removes and joins. It adds two names: `Options` and one measure of work.

## What is wrong today

| Problem | Where it shows |
|---|---|
| **Five places to configure a session** | `Limits`, `Budget`, `Evaluation`, `Schedule`, and a second constructor for a budget from the start |
| **Two bounds on nearly the same thing** | `Limits::operations` and `Budget::logical.operations` refuse with different errors. Only the first leaves early stopping on |
| **An evolution can do less than a session, silently** | `Evolution::new` cannot start under a budget |
| **A setting that changes by itself** | A new session is `Eager`. A resumed one is `OnDemand`, whatever it was when it was saved |
| **Two ways to resume, with different errors** | `resume` returns `Failure`, and `resume_within` returns `Unresumed` |
| **Methods written out twice** | `Probe` repeats seven reading methods of `Session` |
| **Three ways to publish** | `publish`, `publish_with` and `publish_packed`. The last one cannot keep notes |
| **Basic types in the wrong place** | `Id`, `Pin` and `Error` belong to every layer, but live in `snapshot`, the module of the older format |

## Modules and who depends on whom

```text
substitution      replace a region, with evidence
     |
  compute         what must run, and what can be kept
     |
  ordered2        what the graph is, and was
     |
  Id, Pin, Error  names that every layer shares

structures        linked, attributes, identity, undo, ...   (depend on nothing here)
```

- **Dependencies point down only.** `ordered2` never learns that anything is computed. `compute` never learns about substitution.
- **`Id`, `Pin`, `pin` and `Error` move to the crate root.** `snapshot` keeps re-exporting them, so existing code compiles.
- **The structures stay free of both.** An application can use them without storing anything in Knotrail, as QLM does.
- **`ordered2` keeps its name.** It says which format is meant, and its bytes can still change. A lasting name is a decision for v1.0.

## Who owns what

| Thing | Owner | Why |
|---|---|---|
| Operations and what values mean | The consumer. A session holds them until it is dropped | Knotrail never interprets a value |
| Commits and their bytes | `Store` in memory, `Repository` on disk | One place says what a graph is |
| Results, evidence and what is in doubt | `Session` | Only it can keep them consistent |
| The graph a session runs on | The caller, who passes it to each call | A session borrows nothing, so it can be kept anywhere. A graph at another commit is refused |
| Learned commits | `Evolution` prepares them in the caller's store. The caller publishes them | Learning and publishing are separate decisions |
| Saved evidence and cached results | `Archive` | Losing a cached result costs time and never changes an answer |

## `compute`

### One set of options

```rust
#[non_exhaustive]
pub struct Options {
    pub workers: usize,         // 1
    pub remembered: usize,      // bytes of replaced results, 0
    pub evaluation: Evaluation, // Eager
    pub schedule: Schedule,     // Waves
    pub budget: Budget,         // UNLIMITED
}

let mut options = Options::default();
options.workers = 4;
let session = Session::new(ops, &graph, options)?;
```

- `Session::new` and `Evolution::new` both take it, and the budget holds from the start. `Session::within` goes.
- `options()` reads it and `set_options()` replaces it. The four setters on each type go.
- It is `non_exhaustive`, so a later option breaks nobody.

### One way to bound work

`Limits` goes. Its `operations` becomes a third measure in `Budget`, next to logical and physical work:

```rust
pub struct Budget {
    pub logical: Work,     // what the answer takes, whatever is cached
    pub physical: Work,    // what was really done
    pub examined: u64,     // operations looked at
    pub stop: Option<Stop>,
}
```

It has to stay separate. A logical bound must refuse the same calls whatever is held, so it suspends [stopping early](compute.md#stopping-where-values-stay-the-same). A bound on what is examined does not. `Refusal::Limit` goes, and this refuses with `Refusal::Budget` like the others.

**One change of meaning:** the old limit holds for each pass, and one call of an evolution can take several. The new one holds for the whole call.

### Session, evolution and probe

| | Session | Evolution |
|---|---|---|
| Change | `observe`, `intervene`, `withdraw`, `reinstate`, `revise` | The same, with `rebase` for `revise` |
| Compute | `demand`, `settle` | The same |
| Read | `value`, `status`, `pending`, `cause`, `provenance`, `observed`, `blockers`, `basis`, `spent` | Through `session()` |
| Stop early | `skip_provenance`, `trace_provenance`, `find_provenance` | Not available, and documented as such |
| Try | `probe` | `probe` |
| Look after | `check`, `release` | The same |

- **These keep their names and meaning.** They are what consumers already use.
- **A probe reads as a session.** `Probe` gives read access to its `Session`, and `EvolutionProbe` to its `Evolution`, in place of the copied methods. The changes stay written out, so a probe still cannot save, release or change options.
- **`Operations` does not change.** Three methods are required, and the others have safe defaults.

### Saving and resuming

```rust
let archive = Arc::new(Archive::open(&file, codec, capacity)?);
archive.save("name", &session)?;
let session = archive.resume("name", ops, &store, options)?;             // Option<Session>
let resumed = archive.resume_evolution("name", ops, &mut store, options)?; // Option<(Evolution, Evolved)>
```

- `resume_within` and `Archive::with_budget` go, because the options carry the budget.
- Both return `Unresumed`, which tells a damaged archive from a refusal.
- **Resuming never computes results by itself,** except those of editors, without which an evolution has no graph. `options.evaluation` applies from the first change on. So the setting is always the one that the caller chose. As today, `settle` brings everything up to date, and [stopping early](compute.md#stopping-where-values-stay-the-same) needs that first.
- **The two oldest layouts of saved sessions are no longer read.** Nothing since v0.4.2 writes them. Saving once with v0.7.7 moves a session to the present one.

## `ordered2`

| Today | v0.8 |
|---|---|
| `Repository::open`, `open_with` | `open(file, durability)`. The choice between surviving a crash and surviving power loss is worth seeing |
| `publish`, `publish_with`, `publish_packed` | `publish(branch, &commit, &notes)`. A commit too large for SQLite goes to a pack file by itself |
| `load`, `load_mapped` | Both stay. One owns its bytes, the other borrows a mapping |
| `commit`, `merge`, `revert`, `diff`, `audit`, `compact` and the other functions | They stay as they are. Turning them into methods would change every caller and gain nothing |
| `Graph`, `Store`, `Edit`, `Body`, `EdgeDecl`, `Occurrence`, `Row` | They stay as they are |

## Everything around them

| Module | v0.8 |
|---|---|
| `replay`, `watch` | Removed. No consumer uses them. Correcting an earlier step stays on the [roadmap](../roadmap.md) as a requirement, and v0.7.7 is the last version with the code. In `compute`, [topics](compute.md#conclusions-that-rest-on-absence) do what `watch` did |
| `linked`, `attributes`, `identity` | Stay. They are the way to keep a graph that changes in place |
| `outgoing`, `incident`, `holders` | Become private **after QLM's main runs on `linked` and `attributes`**. Those two then re-export what a caller must name, such as `Related` |
| `undo`, `rows`, `chain`, `acyclic`, `compact`, `postings`, `names`, `walk`, `visit` | Stay. QLM runs on them |
| `substitution` | Stays, and follows the new names. It is not part of what v0.8 promises |
| `snapshot`, `journal`, `query`, `cypher` | Not part of this round |

## What v0.8 would promise

| | Promise |
|---|---|
| **Source** | Code for `compute` and `ordered2` keeps compiling in every 0.8 release. This is less than [settled](adopting.md), which needs an application that runs on it |
| **Graphs** | v0.8 reads repositories and packs written by v0.7.7, with the same identities |
| **Saved sessions** | v0.8 resumes what v0.7.7 saved, and finds its cached results. That needs causes to stay the same, bit for bit |
| **Going back** | Not promised. Keep a copy before you save with v0.8 |
| **Meaning** | A refused call changes no result. Workers, caches and early stopping change no result and no cause. Equal values never imply equal future computation |
| **Not promised** | Times, memory, physical work, `substitution`, and which of several refusals is reported when the schedule changes |

## Room for several machines

Nothing here is built for distribution. These properties make it possible later, and v0.8 must not lose them:

- **Commits, states and causes name content, not places.** No path, address, thread or time may enter a cause.
- **A result can already be handed over.** The archive finds one by its cause and stores it through `Codec`. Another machine would need no more than that.
- **What crosses a boundary is explicit.** The inputs of an operation are its ordered uses, its observation and the topics it watches.
- **Evidence and one commit are enough to rebuild a session,** wherever that happens.

One gap stays open: an `Id` is unique only within one graph. Across graphs a reference needs the commit as well, and moving a region between graphs would give up its ids. No consumer needs that yet, so nothing is added.

## Moving from v0.7.7

| v0.7.7 | v0.8 |
|---|---|
| `Limits { operations, workers, remembered }` | `Options`, with `budget.examined` for `operations` |
| `Session::within(ops, &graph, limits, budget)` | `Session::new(ops, &graph, options)` |
| `set_limits`, `set_budget`, `set_evaluation`, `set_schedule` | `set_options` |
| `Refusal::Limit` | `Refusal::Budget(Measure::Examined, Resource::Operations)` |
| `Archive::resume_within`, `with_budget` | `resume` and `resume_evolution` with options |
| `Repository::open(file)` | `open(file, Durability::Device)` |
| `publish_with`, `publish_packed` | `publish(branch, &commit, &notes)` |
| `snapshot::{Id, Pin, Error}` | `knotrail::{Id, Pin, Error}`. The old paths still work |

QLM uses neither `compute` nor `ordered2`, so only the private modules concern it. The command line tool, the importers, the qualification programs and the examples change with each step.

## Order of work

Each step is one pull request with an independent review, and leaves the tests green.

1. Remove `replay` and `watch`.
2. Move `Id`, `Pin` and `Error`.
3. Add `Options` and the bound on examined operations. Pin with tests that the new bound refuses exactly where the old one did for a single pass.
4. Join the ways to resume, and stop reading the two oldest layouts. A file saved by v0.7.7 becomes a fixture, and its cached results must be found.
5. Join the ways to open and publish.
6. After QLM's main has moved: make `outgoing`, `incident` and `holders` private.

Making [wide passes cheaper](../qualify/examples/held.rs) happens alongside and changes no name.

## Decisions to make

1. **One `Options`, with `Limits` gone.** Recommended. It touches every program that opens a session, which is why it should happen now or not at all.
2. **Resuming keeps the evaluation that the caller chose.** Recommended. A program that relied on `OnDemand` after resuming must now say so. Otherwise its first change computes what it affects and what that needs, where it computed nothing before.
3. **`Durability` must be named when opening.** Recommended, though it makes the shortest program one word longer.
4. **A source promise for 0.8 only.** Recommended. A longer one should wait until a consumer runs on `compute`.
