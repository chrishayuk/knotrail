# API of v0.8

**What v0.8.0 changed, and [how to move to it from v0.7.7](#moving-from-v077).** It covers `compute` and `ordered2`, and says what happened to the modules around them. The last section lists what was decided and why.

v0.8 is a smaller engine whose parts have one way to do each thing. So it mostly removes and joins. It adds `Options`, names for what a refusal was about, and a few functions that the [changelog](../CHANGELOG.md) lists.

## What was wrong in v0.7

| Problem | Where it shows |
|---|---|
| **Five places to configure a session** | `Limits`, `Budget`, `Evaluation`, `Schedule`, and a second constructor for a budget from the start |
| **An evolution can do less than a session, silently** | `Evolution::new` cannot start under a budget |
| **A setting that changes by itself** | A new session is `Eager`. A resumed one is `OnDemand`, whatever it was when it was saved |
| **Two ways to resume, with different errors** | `resume` returns `Failure`, and `resume_within` returns `Unresumed` |
| **Methods written out twice** | `Probe` repeats seven reading methods of `Session` |
| **Three ways to publish** | `publish`, `publish_with` and `publish_packed`. Only one of them can keep notes |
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
- **`Id`, `Pin` and `Error` move to the crate root,** without any feature. `pin` moves too, and needs `snapshot` for its digest. The module `snapshot` keeps re-exporting all four, so existing code compiles.
- **`identity::Id` becomes `identity::Handle`.** It is not the number of a node, and two types called `Id` would be confused.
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
pub struct Options {
    pub operations: usize,      // examined in one pass
    pub workers: usize,
    pub remembered: usize,      // bytes of replaced results
    pub evaluation: Evaluation,
    pub schedule: Schedule,
    pub budget: Budget,         // for each call
}

const OPTIONS: Options = Options { workers: 4, ..Options::DEFAULT };
let session = Session::new(ops, &graph, OPTIONS)?;
```

- `Session::new` and `Evolution::new` both take it, and the budget holds from the start. `Session::within` and `Limits` go.
- `options()` reads it, and `change_options(|options| options.budget = budget)` changes any part of it. The setters on each type go.
- **`Options::DEFAULT` bounds nothing,** uses one worker, remembers nothing and computes with the change. In v0.7 every caller had to choose a bound on operations. Most programs wrote a very large number, so it is now a choice.
- It is a plain struct, so it can be a constant. It is `Clone` and not `Copy`, because it holds the budget. A new field would break code that writes all of them, so none is added within 0.8. `Resource` and `Measure`, which say in a refusal what ran out, are `#[non_exhaustive]`, so a `match` on them needs an arm for the rest.

**The bound on examined operations stays what it is.** It holds for each pass, so it follows the size of the graph and the reach of one change. A bound for a whole call would have to grow with the history of an evolution, or a session that could be resumed yesterday would be refused tomorrow. It never depends on what is cached. It does depend on [stopping early](compute.md#stopping-where-values-stay-the-same), which examines less, and unlike a bound on logical work it leaves that on. It keeps its own refusal, `Refusal::Limit`.

### Session, evolution and probe

| | Session | Evolution |
|---|---|---|
| Change | `observe`, `intervene`, `withdraw`, `reinstate`, `revise` | The same, with `rebase` for `revise` |
| Compute | `demand`, `settle` | The same |
| Read | `value`, `status`, `pending`, `cause`, `provenance`, `observed`, `blockers`, `basis`, `spent` | Through `session()` |
| Stop early | `skip_provenance`, `trace_provenance`, `find_provenance` | Not available. The guide says so |
| Try | `probe` | `probe` |
| Look after | `check`, `release` | The same |

- **These keep their names and meaning.** They are what consumers already use.
- **A probe reads as a session.** `Probe` gives read access to its `Session`, and `EvolutionProbe` to its `Evolution`, in place of the copied methods. The changes stay written out, so a probe still cannot release or change options, and `Archive` refuses to save one.
- **`Operations` changes in one place.** `waits` returns a `Result`, like `select` and `run`, so an operation that cannot say what it waits for refuses the change. Three methods are required, and the others have safe defaults.
- **Refusals say what was wrong and where.** `Refusal::Graph` stood for several mistakes. `Absent` names the tick, occurrence, observation or released result that is not there. `Stranded` names an occurrence that was given a value and that the new graph lacks. `OtherGraph` means that the session follows another graph. `Foreign` names an operation that asked for something it does not have.

### Saving and resuming

```rust
let archive = Arc::new(Archive::open(&file, codec, capacity)?);
archive.save("name", &session)?;
archive.save_evolution("learner", &evolution)?;
let session = archive.resume("name", ops, &store, options)?;             // Option<Session>
let resumed = archive.resume_evolution("learner", ops, &mut store, options)?; // Option<(Evolution, Evolved)>
```

- `resume_within` and `Archive::with_budget` go, because the options carry the budget.
- **Sessions and evolutions keep a pair of methods each.** Joining them would hide a real difference: an evolution derives graphs, so it needs a store that it can write to, and it returns the commits it made.
- Both return `Unresumed`, which tells a damaged archive from a refusal.
- **Resuming never computes results by itself,** except those of editors, without which an evolution has no graph. `options.evaluation` applies from the first change on: that one computes what it affects, and a new tick also whatever is in doubt at it, which after resuming is every occurrence once. So the setting is always the one that the caller chose. As before, `settle` brings everything up to date, and [stopping early](compute.md#stopping-where-values-stay-the-same) needs that first.
- `with_most_written`, `written`, `held` and `rejected` stay as they are.
- **The two oldest layouts of saved sessions are no longer read.** Nothing since v0.4.2 writes them. Saving once with v0.7.7 moves a session to the present one.

## `ordered2`

| v0.7.7 | v0.8 |
|---|---|
| `Repository::open`, `open_with` | `create(file, durability)` for a new one and `open(file, durability)` for one that is there. The choice between surviving a crash and surviving power loss is worth seeing. `look(file, \|repository\| ...)` is new, for whoever only reads. It hands out no handle, since one that leaves no trace would not see later commits |
| `publish`, `publish_with`, `publish_packed` | `publish(branch, &commit, &notes)` and `publish_packed` with the same arguments. Which one to use stays the caller's choice, because only the caller knows what comes next |
| `load`, `load_mapped` | Both stay. One owns its bytes, the other borrows a mapping |
| `commit`, `merge`, `revert`, `diff`, `audit`, `compact` and the other functions | They stay as they are. Turning them into methods would change every caller and gain nothing |
| `Graph`, `Store`, `Edit`, `Body`, `EdgeDecl`, `Occurrence`, `Row` | They stay as they are |

## Everything around them

| Module | v0.8 |
|---|---|
| `replay`, `watch` | Removed. No consumer uses them. Correcting an earlier step stays on the [roadmap](../roadmap.md) as a requirement, and v0.7.7 is the last version with the code. In `compute`, [topics](compute.md#conclusions-that-rest-on-absence) do what `watch` did |
| `linked`, `attributes`, `identity` | Stay. They are the way to keep a graph that changes in place |
| `outgoing`, `incident`, `holders` | Private. Name `Outgoing`, `Related` and `Incoming` from `linked`. For `Holders` see [below](#moving-from-v077) |
| `undo`, `rows`, `chain`, `acyclic`, `compact`, `postings`, `names`, `walk` and the function `visit` | Stay. QLM runs on them |
| `substitution` | Stays, and follows the new names. It is not part of what v0.8 promises |
| `snapshot`, `journal`, `query`, `cypher` | Not part of this round |

## What v0.8 promises

| | Promise |
|---|---|
| **Source** | Code for `compute` and `ordered2` keeps compiling in every 0.8 release. This is less than [settled](adopting.md), which needs an application that runs on it |
| **Graphs** | v0.8 reads repositories and packs written by v0.7.7, with the same identities |
| **Saved sessions** | v0.8 resumes what v0.7.7 saved, and finds its cached results. That needs causes to stay the same, bit for bit |
| **Going back** | Not promised. Keep a copy before you save with v0.8 |
| **Meaning** | A refused call changes no result. Workers, caches and early stopping change no result and no cause. Equal values never imply equal future computation |
| **Not promised** | Times, memory, physical work, `substitution`, stopping early in an evolution, and which of several refusals is reported under `Schedule::OneByOne` |

## Several machines

Nothing here is built for them. What must not be lost is in the [roadmap](../roadmap.md#keep-distribution-possible).

## Moving from v0.7.7

| v0.7.7 | v0.8 |
|---|---|
| `Limits { operations, workers, remembered }` | `Options { operations, workers, remembered, ..Options::DEFAULT }` |
| `Session::within(ops, &graph, limits, budget)` | `Session::new(ops, &graph, options)` |
| `Session::new` and `Evolution::new` fail with `Error` | They fail with `Refusal`, since a budget can stop them |
| `set_limits`, `set_budget`, `set_evaluation`, `set_schedule` | `change_options` |
| `Archive::resume_within`, `with_budget` | `resume` and `resume_evolution` with options. The budget then stays in force. To bound only the resuming, call `change_options` afterwards |
| Relying on `OnDemand` after resuming | Say so in the options |
| `Repository::open(file)` | `create(file, Durability::Device)` if there is none yet, otherwise `open(file, Durability::Device)`. `open` fails with `NotFound` if nothing is there. A path is never read as a URI, and `open` takes no `:memory:`. A repository that you opened through a `file:` URI and that has packs needs one `compact` with v0.7.8 under that name first |
| `Repository::open_with(file, durability)` | `open(file, durability)`, or `create` |
| `backup` to a name that is there, such as an empty file from `mktemp` | Refused. Give a name that is free, with no `-wal` or `-journal` beside it |
| `publish(branch, &commit)`, `publish_with` | `publish(branch, &commit, &notes)`, with `&[]` for none |
| `identity::Id`, `Identities::id(node)` | `identity::Handle`, `Identities::handle(node)` |
| `incident::Incoming`, `outgoing::{Outgoing, Related}` | `linked::{Incoming, Outgoing, Related}`, with the same methods |
| `holders::Holders` | Where it stood beside your own values, use [`postings::Postings`](architecture.md#values-in-order-of-arrival) with the pair of attribute and value as its value, and `remove_and_release` in place of `remove`. A question then needs an owned pair, and two indexes cannot be compared with `==`. [`Attributes`](architecture.md#attributes-and-who-holds-a-value) replaces it where the owners are nodes that it numbers, with one value for each attribute. |
| `Panel { limits, .. }` | `Panel { options, .. }` |
| Passing one `Limits` twice | `options.clone()`, or a constant |
| `snapshot::{Id, Pin, Error}` | `knotrail::{Id, Pin, Error}`. The old paths still work |
| `Operations::waits` returns a list | It returns a `Result`, so wrap that in `Ok` |
| `Refusal::Graph` with `Missing`, `Stale` or `Invalid` for a mistake in the call | `Absent`, `OtherGraph`, `Stranded` and `Foreign` name the mistake and the place. **The old patterns still compile and no longer match** |
| A `match` that names every variant of an error | One more arm for the rest. The types that say why something was refused are `#[non_exhaustive]`, so a new reason breaks nothing later |
| Printing an error and all its sources | `{error}` alone tells everything. `source` goes on behind it |
| A `match` on `Verdict` or on `substitution::Refusal` | One arm more each, `Within` and `Displaced` |
| `replay`, `watch` | Copy the module from v0.7.7, or use [topics](compute.md#conclusions-that-rest-on-absence) |
| A trait of yours on `Probe` that calls `self.value(…)` or another method that reads | Call it on the session: `Session::value(self, …)`. The method of the probe is gone, so the call would find your own trait and never end |
| A session saved before v0.4.2 | Resume it with v0.7.7 and save it again |
| Branching from the past by making a branch at each step | `branch_at` starts one at any published commit |

QLM uses neither `compute` nor `ordered2`, so only the private modules concern it.

## What was decided

1. **One `Options`, and `Limits` goes.** It touches every program that opens a session, so it happens now or not at all.
2. **Resuming keeps the evaluation that the caller chose.** A program that relied on `OnDemand` must say so. Otherwise its first change computes what it affects and what that needs, where it computed nothing before.
3. **`Durability` is named when opening.** The shortest program gets one word longer, and nobody finds out afterwards which one they had.
4. **A source promise for 0.8 only.** A longer one waits until a consumer runs on `compute`.
5. **No bound for a whole call on examined operations.** It was proposed, and the review showed why it would be wrong.
