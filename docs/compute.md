# Incremental execution

[Follow one changed weight](operations/update.md) · [Demand a pending value](operations/demand.md) · [Replay an earlier correction](operations/replay.md) · [Wait](operations/wait.md) · [Learn a connection](operations/learn.md) · [Try it from the command line](cli.md#run-a-graph-that-waits-and-changes)

**Available. The API is from before 1.0 and can change,** and the [format on disk](adopting.md#replace-your-own-graph-structures) is experimental. Enable the `compute` feature to use it, and `sqlite` to save sessions in the repository of their graphs. It runs over [ordered2](ordered2.md) graphs.

Change one weight, add an observation or replace a result, and only the operations it can affect are examined. The answer must equal a run from nothing, bit for bit, now and on every later input.

Start with the [power grid example](../examples/incremental.rs). It changes one line, loses a plant, opens a reserve line, saves the session and resumes it.

```sh
cargo run --locked -p knotrail --example incremental --all-features
```

## Who does what

| Knotrail | Consumer |
|---|---|
| Follows ordered dependencies through the graph | Declares every dependency as a use |
| Orders and schedules operations | Implements them as deterministic functions |
| Reads a candidate dependency only when chosen | Chooses, from the inputs already known |
| Decides what to run and what to keep | Names its implementation and outside resources in `version` |
| Keeps, saves, evicts and explains results | Says which uses need the value alone, and how to encode values |

A consumer implements `Operations`. Knotrail never interprets a label, a value or a delay.

## What surprises at first

- **By default an equal value stops nothing.** A use depends on the whole [history](#values-and-evidence) of its target unless `dependence` says otherwise. So every operation behind a change runs again if it looks at an input whose history changed, though all values are as before. An occurrence that reads its own last value has a new history at every tick, and so has whatever looks at it. If the value says all that its readers need, answer `Dependence::Value`.
- **Examined is not ran.** `spent().logical.operations` counts what was looked at, `trace.ran()` what ran.
- **After a refusal for want of budget, `spent()` says how far the call came.** That can depend on what was held in memory. Which budget is enough and what a finished call is charged never do.
- **Take each change back with its own call.** `withdraw` is for an observation. A replacement goes with `intervene` and `None`.
- **After opening, what was settled holds, and the rest is in doubt.** Nothing runs, unless an evolution has to derive its graphs again. Ask with `demand` or `settle`.
- **Who holds what.** A session owns its operations and borrows no graph. You pass the graph to each call. `Sessions` is shared through an `Arc`, because an opened session looks for results in it later.

## Causes

> Equal current outputs never imply equivalent future computation.

Each result has a cause: a digest of the operation's version, occurrence and declaration, each ordered use, and the history of every input, or [only its value](#values-and-evidence) where the use says so. Observations and replacements count too. A result is reused only while its cause is unchanged.

Two operations with equal outputs and different causes stay distinct. So do two identical uses of one target. This is stricter than comparing outputs and sometimes repeats work.

## Values and evidence

An edit can change the graph, a value and the reason for a value, each without the others. 4 + 3 is 7, just like 3 + 4. A bill that needs the 7 has nothing to do. An audit that records how the 7 came about does.

So each use can say what its reader depends on, through `dependence`:

| | `Dependence::History`, the default | `Dependence::Value` |
|---|---|---|
| The reader runs again when | Anything behind the input changes | The identity of the input's value changes |
| The operation is given | The value and `Input::history` | The value only |

**`Value` is only safe if the identity covers everything the reader could take from the value**, hidden state for later ticks included. Two uses of one target can differ.

`Session::check` looks for mistakes. It computes everything from nothing, sharing nothing between ticks, and names the operations at which held results begin to differ, with their value-only uses. An input without a current result cannot be compared, and is listed as `unchecked`. This costs a whole run per tick, so call it in tests after some changes.

**An empty list of `mismatches` is not enough.** `not_compared` counts the results at those ticks that the session does not have now, because they are lost, released or in doubt, and `compared` the others. `check` brings none back. Right after opening from a checkpoint most are missing. `is_clean` is true only if nothing differs and nothing was left out. Settle or demand the rest first, and check again.

A clean answer has limits too:

- A wrong declaration that never kept a wrong result goes unnoticed.
- `Evolution::check` does not compare the edits that operations proposed.
- After `release`, a wrong result may have been replaced by a right one while its readers kept theirs, so check before releasing.

Values are compared by `identity`, so if that leaves something out, the operation named is the first whose own result shows it, not the one at fault.

Every result also has a `provenance`, which covers all of its history whatever its uses depend on. When only the evidence changed, a kept result gets its new provenance without running, and the trace says `NewProvenance`. A use that depends on history sees this too, so an audit notices a change even behind results that were kept. If every use depends on history, provenance and cause are the same.

The [audit example](../examples/audit.rs) swaps the operands and goes back:

```sh
cargo run --locked -p knotrail --example audit --all-features
```

Four figures tell the kinds of work apart. `spent().invalidated` counts results newly put in doubt, `logical.operations` those examined and `physical.operations` those that ran. `Trace::reused` counts results that were found instead of computed.

**Keeping a result is not free.** With cheap operations, examining costs nearly as much as running. A swap of two operands, with a chain of additions behind it, fastest of five on an M3 Max that was also doing other work:

| Operations behind | Examined | Ran, history | Ran, value | Time, history | Time, value |
|---|---:|---:|---:|---:|---:|
| 1,000 | 1,001 | 1,001 | 1 | 3.1 ms | 2.9 ms |
| 10,000 | 10,001 | 10,001 | 1 | 36 ms | 34 ms |
| 100,000 | 100,001 | 100,001 | 1 | 429 ms | 397 ms |
| 1,000,000 | 1,000,001 | 1,000,001 | 1 | 4.9 s | 4.3 s |

So depending on the value alone pays when operations are expensive, or when the engine may [stop early](#stopping-where-values-stay-the-same). Measure it yourself:

```sh
cargo run --release --locked -p knotrail --example propagation --all-features -- 100000
```

**A value's identity is worked out only when something asks for it:** a reader that depends on the value alone, a save, a checkpoint, `check`, the effects of a probe, or what a change reports. A reader by history names its input by how it came about, so with large values the default costs much less than depending on the value. A chain of 12 operations over rows of numbers, one input a tick, one worker, on an M3 Max, in microseconds for one input, median of five:

| Numbers in a row | Plain loop | Session, history | Session, value | Identities asked, history | Identities asked, value |
|---:|---:|---:|---:|---:|---:|
| 1,000 | 4.1 | 35.9 | 67.0 | 1 | 12 |
| 4,000 | 16.2 | 49.2 | 172.6 | 1 | 12 |
| 12,000 | 58.4 | 86.1 | 464.6 | 1 | 12 |

The one identity by history is that of the observation, which is part of the cause of what observed it. When every identity was worked out as soon as a result was made, it was 13 for each input, and the session by history took 500.6 microseconds at 12,000 numbers. [Stopping early](#stopping-where-values-stay-the-same) compares a result with the one before by identity only where its provenance cannot tell them apart and its cause differs. In this chain that is the end of it, which nobody reads: 2 identities an input, and 128.8 microseconds and not 505.5. With small values the two take the same time: 32 to 42 microseconds at 1 and 16 numbers, before and after.

## Stopping where values stay the same

To give every result its provenance, a change has to be followed to the end, even behind a value that did not change. `Session::skip_provenance` lets the engine stop there, unless something further on depends on history. The same swap as above with a chain behind it, without and with one audit of the total, fastest of five on the same busy machine:

| Operations behind | Examined, all | Stopping early | With the audit | Time, all | Stopping early | With the audit |
|---|---:|---:|---:|---:|---:|---:|
| 1,000 | 1,001 | 1 | 2 | 4.9 ms | 0.02 ms | 0.03 ms |
| 100,000 | 100,001 | 1 | 2 | 516 ms | 0.02 ms | 0.04 ms |
| 1,000,000 | 1,000,001 | 1 | 2 | 5.5 s | 0.03 ms | 0.05 ms |

Beginning looks at every use once, which took 0.8 s at a million operations. It keeps 34 bytes for each operation, and needs up to 61 for a while. Everything with a use that depends on history behind it takes some more.

Values, causes and statuses are the same as without it. So is all provenance that a use depends on: a change of that alone is still followed, but only towards those who can tell. What differs:

- **Other provenance is not kept.** `Session::provenance` returns None for it rather than an old answer. `Session::find_provenance` works out one from all that it rests on, without running anything. At the end of the chain of a million that took 2.8 s, each time. `Session::trace_provenance` goes back to keeping all of it.
- **Undelayed uses must not form a cycle**, not even one that is never selected. Otherwise `skip_provenance` returns false and changes nothing. An edit that closes one ends it: that call looks at every result at every tick once. `Session::traces_provenance` tells whether that happened.
- **Logical work counts what was reached**, which can be less than a cold run would count. A budget that bounds logical work must refuse the same calls whatever is held, so under one a change is still followed all the way.
- An edit after which a use depends on history looks up the provenance of all that lies behind it. Its reads count as physical work. It puts no result in doubt and counts as no logical work, unless something it needs was released or is in doubt already.
- The first tick, evaluation on demand and any call that finds results in doubt also follow everything. An `Evolution` always does.
- **With [`Options::held_ticks`](#limits-on-memory) a change ends at the same place and is charged the same.** If the result to compare with was let go, it is computed again first, from what was there before the change. That counts as `Spent::restoring`, so stopping early saves less there.

What it does not save is looking through the direct readers of a result whose provenance somebody needs. If the total has a million readers and one of them is the audit, 2 operations are examined, but 2 million uses are read, in 0.46 s. After an edit removes the last use that depends on history, the engine goes on as if it were there until `skip_provenance` is called again.

The engine keeps a height for every operation, above those of its undelayed inputs, and computes lower ones first. So nothing runs with some inputs from before the change and some from after it.

### On a real model

[`qualify/larql`](../qualify/larql/src/main.rs) runs TinyStories, a small pretrained language model, as a graph: one operation for each norm, projection, attention, feed-forward part and addition at each of 16 positions. The numbers come from [LARQL](https://github.com/chrishayuk/larql), called one operation at a time. Every row that a layer passes on, and the final scores, equal LARQL's own run of the checkpoint bit for bit.

Exchanging the operands of an addition gives the same bits. This was done at every addition of the model. Each time one operation ran and one was examined:

| Model | Operations | Additions | Ran and examined, stopping early | Examined, all | Would run if every use depended on history |
|---|---:|---:|---:|---:|---:|
| 1M | 1,089 | 272 | 272 | 67,202 | 67,202 |
| 8M | 1,089 | 272 | 272 | 67,202 | 67,202 |
| 33M | 577 | 144 | 144 | 16,322 | 16,322 |

Time for one change, the fastest of 9, 5 and 3 runs, median over the changes of that kind. The loop computes the whole model again without a graph. The machine, an M3 Max with 16 cores, had a load between 50 and 104 from other work, so take the ratios as rough:

| Change | Model | Following all | Stopping early | Loop | Peak, following all | Peak, early |
|---|---|---:|---:|---:|---:|---:|
| Exchange at the first addition of a position | 1M | 5.6 ms | 0.02 ms | 2.1 ms | 511 KB | 16 KB |
| | 8M | 5.0 ms | 0.03 ms | 8.0 ms | 511 KB | 16 KB |
| | 33M | 2.2 ms | 0.02 ms | 27 ms | 261 KB | 20 KB |
| Another token | 1M | 6.5 ms | 5.5 ms | 2.1 ms | 1,337 KB | 1,726 KB |
| | 8M | 10.9 ms | 8.8 ms | 8.0 ms | 2,103 KB | 2,492 KB |
| | 33M | 13.1 ms | 14.7 ms | 27 ms | 2,326 KB | 2,523 KB |

- **On the smallest model, the plain loop is faster whenever a change reaches much of it.** Its operations take about 2 µs, less than keeping track of them.
- **Stopping early takes more memory when values do change.** The highest peak was 2.9 MB instead of 2.2 MB on 1M, 4.5 instead of 3.8 on 8M and 4.9 instead of 4.5 on 33M. The loop took 0.7, 1.1 and 1.4 MB. Weights are in none of these figures.
- **Asking for history later is not free.** Adding an audit of the scores on 1M examined 984 operations instead of 1, to find the history that nobody had kept. None of them ran again.

After each of 682 steps on 1M, all results were compared byte for byte with a plain run, and causes and provenance with a new session. Nothing differed: 3.0 million values, then 0.2 million more after a restart in a new process. The steps include 300 probes, 89 refused or stopped calls, and differences that no value showed until a later edit. The 16 positions are far fewer than the window of 256 of local attention. Only the model with random weights in its test has a window short enough to cut anything off.

```sh
cargo run --release --locked --manifest-path qualify/larql/Cargo.toml -- CHECKPOINT
```

`CHECKPOINT` is a directory with `config.json` and `model.safetensors`. Without one the program says `SKIPPED`. It is not in the workspace, so CI does not build it. The checks themselves are in [`qualify`](../qualify/src/lib.rs), which knows nothing of models. It takes a graph, operations and a list of changes, and CI runs it on a [building schedule](../qualify/tests/schedule.rs).

## Inputs that were not looked at

The engine notes which inputs an operation looks at while it runs. If only the others change, the result is kept. **Nothing has to be declared for this.** An operation is a function of what it looks at, so it would do the same again.

| Changed | What happens |
|---|---|
| Only inputs that it did not look at | It does not run. Its result gets the new cause, and the trace says `Unread` |
| An input that it looked at, its own declaration, its uses, its observation or a topic it watches | It runs |
| What a reader of its history sees | A new cause, so that reader runs. A reader of the value does not |

Looking means calling `Input::read`, `value` or `history`, in `waits`, `cost` or `run`, or printing the input. What `select` looks at counts apart: it is asked again when that changes, and the operation runs only if it now chooses something else. The use itself, with its weight and label, is always known and does not count. So read late: check the condition first, then only the input it leads to.

A run that left something out keeps a note of about 50 bytes and one bit for each input, which counts towards `Options::remembered`. For all other results this takes 8 bytes more. If an input that was left out starts to wait, the operation waits too and runs afterwards. Results that were saved have none, so those operations run once more when an input changes. Budgets count a kept result like a run in logical work.

## Which method made a result

`Operations::version` covers everything that all operations share. Numerical rules that hold for all of them, such as the rounding, can be named apart in `Operations::numerics`. They are part of every cause, so nothing is used again under other rules. If single ones can be carried out in different ways, by another kernel, memory layout, precision or batch size, name that in `Operations::methods`. A change of each means something else:

| Changed | After a restart |
|---|---|
| `version` or `numerics`, or the version of the codec | `Sessions` refuses to open and names what differs. Nothing runs. |
| The method of some operations | Those run again, and what reads their history. A reader that [depends on the value alone](#values-and-evidence) runs only if the value differs |
| The method of some operations, in an evolution | The same, if every tick learns the same commit as before. **Otherwise opening is refused** as `Unmade::OtherCommit`, with the first tick that differs and both commits. The saved evolution stays as it is |

Methods that agree on paper can differ in the last bits, so a result is never used again under another one. Knotrail compares the names and does not interpret them.

**`Methods` gives two answers:** `of` names the method of one occurrence, and `name` names all of them together. `name` has to change whenever `of` answers differently for any occurrence, also for one that the graph no longer has. A saved session holds it. Under another name, or with methods on one side only, no result is taken to hold where it held. Each is found by its cause, which has the method in it, or computed. So opening asks about no occurrence. The name is trusted like `version`: if it stays the same by mistake, old results go on.

An evolution opened under other methods derives every graph again and compares each tick, because the same edits can be learned at another tick and end in the same commit. After a refusal, open it with the methods that it was saved with, or begin a new evolution. If a row of a tick is lost, nothing says what was learned, and opening is refused as `Failed::Tick` or `Failed::Ticks`. Open it with the methods that it was saved with and save it once. That writes the row again, and then other methods can be compared.

**`version` covers every other answer of the consumer:** `run`, `delay`, `dependence`, `is_candidate`, `select`, `waits`, `accepts_pending`, `topics`, `watches`, `identity`, `cost` and `size`, and `is_editor` and `edits` of an evolution. If one of them changes under the same version, the engine cannot notice it, and saved results are used as they are, **also by other sessions of the same repository**. So give a new version whenever an operation can give something else. [What to do if that was missed](#when-a-result-was-found-to-be-wrong) is below.

## What a result rests on

`Session::basis` lists what a current result, or the waiting for one, rests on directly: a replacement, an observation, every use with what it gave and whether the operation looked at it, to select others or in its run, and what was found under each topic. An empty topic is listed too, because the result rests on there being nothing. To go further back, ask the same about the uses. No operation runs for this.

## Time

Each observation is one tick. A use can read an earlier tick, so state and delayed effects are ordinary dependencies. A cycle needs at least one delayed use. Observed values apply to their own tick only.

`Session` holds one graph revision over all ticks so far.

| Call | Starts from |
|---|---|
| `observe` | Operations with new or expired observations, and delayed uses |
| `revise` | Operations whose declaration or uses differ between two commits |
| `intervene` | One operation at one tick |

A change marks everything downstream as stale. Evaluation then works backwards from the results that are wanted and runs only what they need. The trace says whether each operation ran, kept its cause, was kept with new provenance, was remembered in memory, was recalled from the repository, was replaced or was not examined, and how long each run took. Independent operations can run on several threads without changing results or outcomes.

By default a change is computed at once. With `Evaluation::OnDemand` in the [options](#how-a-session-works) it is only marked, and `demand` or `settle` computes later.

### How a session works

`Session::new`, `Evolution::new` and both ways to open a saved one take `Options`: the most operations examined in one pass, the number of workers, the bytes of superseded results to remember, when to compute, in which order, and a budget for each call. `Options::DEFAULT` bounds nothing. `change_options` changes any of them for later calls:

```rust,ignore
const OPTIONS: Options = Options { workers: 4, ..Options::DEFAULT };
let mut session = Session::new(operations, &graph, OPTIONS)?;
session.change_options(|options| options.evaluation = Evaluation::OnDemand);
```

The options never change a result, a cause or a provenance.

**The first refusal ends the pass.** With one worker nothing is asked of the consumer after it. Several workers begin nothing that comes later in the order than a refusal they know of, though what has begun runs to its end. The refusal reported is always the first in the order of places, however many work. A bound on physical reads makes selection run on one worker, so that this holds there too. The one exception is a panic in the consumer's code: several workers may have begun an operation that panics behind one that refused, and then the panic comes through.

A pass goes in waves of operations whose inputs are all known. Each wave first selects for every operation, then asks what each waits for and costs, and then runs them. So `select`, `waits` and `cost` of a whole wave come before its first run and must have no side effects.

| What a consumer can rely on | |
|---|---|
| Purity | `select`, `waits`, `cost`, `run` and the descriptive methods depend only on their arguments and have no side effects. The engine may call them again, on any thread, or not at all |
| Order of calls | Inputs before readers. Within a wave, selection for all, then waits and cost for all, then runs. For a result that is reused, the cost is asked right after its selection. With one worker each of these steps goes in ascending order of tick and occurrence |
| Failure | The first refusal in that order is reported. Nothing later in the order begins once it is known. With one worker nothing at all is called after it |
| Stopping | The caller's stop is asked before each row and each run. Between them only a running operation can delay it. What finishes after a stop is not used |
| Afterwards | The session is as it was before the call. The same call then gives what it would have given at first |
| Strictly in turn | `Schedule::OneByOne` in the options finishes each operation, and first the inputs it needs, before it asks anything about the next. After a refusal not even the cost of a later one is asked for. It uses one thread, charges the same logically and gives the same results. A budget can then run out after part of the work was done, and if several operations would refuse, the one reported can differ from the one in waves |

A refused or stopped call changes no result. What it had finished may still be remembered, which can only make a later call cheaper.

## What a call may spend

`Options::budget` bounds each call with everything it wakes, and the first of them creates or resumes the session. It covers a chain of waiting operations, later graphs derived again and a whole `settle`. The [budgets example](../examples/budgets.rs) refuses a change, repeats it, goes back and runs into a deadline:

```sh
cargo run --example budgets --features compute
```

There are two measures, each with its own bound.

| | Logical | Physical |
|---|---|---|
| Question | What does the answer take? | What was really done? |
| `operations` | Every operation examined, at each tick | Operations that ran |
| `reads` | Every use of those operations once, whether or not it was selected | Every look at a use, repeats, the search for what to wake and the comparison of two commits included |
| `cost` | Units that `Operations::cost` declares, for reused results too | The same for operations that ran |
| `bytes` | Size of the results | Size of those that ran or were found among the saved ones |
| `edits` | Edits proposed | The same |

**A full cache allows no more than an empty one.** Reuse lowers only the physical figures. So while a session runs, a logical bound refuses the same calls whatever is remembered and however many threads run. Physical bounds protect the machine and do depend on it.

**Opening a saved session moves no logical bound.** Results that the limit in bytes dropped, or that were lost or damaged, are `Status::Lost` then. Bringing them back is no logical work of a call. So every call after opening is refused at the same logical point as in a session that never stopped, whatever that limit is. That work is bounded apart by `Options::restoring`, for each call. A call that needs more is refused as `Measure::Restoring`, and `Spent::restoring` says how much it was. **It has no bound unless you set one,** and a physical bound covers it as well.

**A save writes down what was in doubt,** so that is logical work after opening too, whatever else is gone. If that list is damaged, or was left out by a recovery, bringing back a lost result is logical work as well, and `Session::owes` says so. A call can then be refused that passes without a stop. Only a session that v0.9.0 saved can restore for nothing what was in doubt. See [What a call is charged after an opening](dropped-ranges.md).

**What `release` gives up after opening is logical work to have again,** also if it was lost before. If only a lost result reads it, it is computed to restore that one, which is no logical work, and is given up again.

- Work is charged before it is done. Bytes are the exception, because a size is known only afterwards. They are charged before a result is kept.
- `Budget::stop` is a function that returns true to end the call. Give it a flag, a deadline or both. It is asked before each row is read, before each operation runs and between the steps of the engine's own bookkeeping. A call that already has all results finishes. [Stopping takes effect](performance.md#how-soon-a-stop-takes-effect) at once in most cases. A long operation should ask `call.is_stopped()` itself.
- `spent` reports both measures for the last call, refused or not, and how many changes were taken back. A wave is charged as a whole before it runs, so after an operation refused the figures include those behind it that never ran.
- Following another commit compares it with the last one. That looks at the uses of whole chunks, up to 128 each, so a single edit counts a few hundred physical reads whatever the size of the graph. It adds nothing to the logical figures.
- **Not covered:** saving a session, which has [its own limit](#memory-and-restarts).
- Creating or resuming a session looks at every use once, which counts as physical reads. Resuming an evolution also derives its graphs again, in the same call. The budget stays in force afterwards. To bound only the resuming, lift it with `change_options`.
- **Memory** has no field, because the engine cannot see what your values and your other data take. Your program can count what it allocates and let `Budget::stop` compare that with a ceiling. The call then ends with everything undone. See [a ceiling on memory](performance.md#a-ceiling-on-memory).
- `release` and resuming give results up. Computing them again counts as new work in both measures.
- `Options::operations` bounds each pass, and not the whole call. `remembered` and `retained` report the bytes held between calls.

## Trying a change

`Session::probe` makes any changes, shows what they do and takes them all back, even if your code panics. The session is then exactly as before.

```rust,ignore
let effects = session.probe(|probe| {
    let trace = probe.intervene(&graph, tick, node, Some(value))?;
    println!("{} ran, {} reused", trace.ran(), trace.reused());
    Ok(probe.effects().len())
})?;
```

| Question | Where the answer is |
|---|---|
| What was in reach, ran or was reused? | The `Trace` of each call |
| Whose value or waiting is different now? | `Probe::effects`, with before and after |
| Whose reason alone is different? | `NewProvenance` in the `Trace` |
| What did it take? | `Probe::spent` |

Several changes can follow each other, ticks included. One that is refused changes nothing, and the probe goes on. Results that were computed are remembered as far as `Options::remembered` allows, so doing the same for good need not run them again.

**Eligibility and contribution are different questions.** Taking away what an operation adds leaves the choice as it was. Taking away its right to be chosen lets another one take its place. The [vote example](../examples/vote.rs) tries both, by giving the choice an occurrence of its own:

```sh
cargo run --locked -p knotrail --example vote --all-features
```

`Evolution::probe` does the same for [operations that edit the graph](#operations-that-edit-the-graph). It follows every graph that would be learned, and afterwards the evolution runs on the ones it had. Commits prepared in a probe stay in the store without anything referring to them.

What a trial costs follows from what the change reaches, not from the size of the graph. See the [measurements](performance.md#trying-a-change-and-taking-it-back).

**Trying again is cheaper than the first time, and so is the next tick.** A session keeps what trials and ticks read of the graph, and what `delay` and `dependence` said of each use. Four things follow:

| | |
|---|---|
| What it keeps | What it read of the commit that it follows, up to about 16 MiB for each session. Of an earlier commit only what is the same there, up to 64 commits back. What finds no room is read each time. The very first tick keeps nothing, since it reads the whole graph once. No option sets the size, and nothing reports it |
| When it goes | What a new commit changes goes with it, all of it if the session is told to follow something else, and the rest with the session. It stays in memory after a call |
| What a budget says | The same as without it. Every read is charged, and the stop is asked as often |
| What is not noticed | Damage to the store in something that was already kept. `Session::check` reads operations and their uses from the store again |

The [figures](performance.md#trying-one-change-after-another) show what it saves.

## Dependencies chosen while running

A consumer can mark a use as a candidate. Knotrail then asks `select` which candidates to read once the other inputs are known. A blocked candidate is never computed for that reader, and a change behind it does not rerun the reader. `select` is asked again whenever the other inputs change, so an observation can open a use that was blocked before. The reader then sees every edit made in the meantime.

The declaration of a blocked use still counts towards the cause, because the operation can see its weight.

## Operations that wait

On demand means that nobody has asked yet. Pending means that somebody asked and something is missing. A pending operation keeps its place, survives a restart and completes by itself once what it needs arrives.

The [approvals example](../examples/approvals.rs) needs a price and two of three approvals, which come in on different days. Then one is withdrawn:

```sh
cargo run --locked -p knotrail --example approvals --all-features
```

- **Most operations need no code for this.** An operation whose input is pending is pending too, and does not run. `accepts_pending` lets a use through as `Read::Pending`, for an operation that can go on with part of its inputs.
- **`waits` names what else is missing:** an observation, one of its uses, or an edit to its own declaration or row. The last covers a relationship that must appear and one that must go.
- **Pending is a result with a cause.** Whatever the operation could read is part of that cause, so any change to it asks again, and so on down the chain in the same call. `waits` only explains. If it names the wrong thing, no wake-up is lost.
- **Alternatives stand side by side** as separate occurrences. They can share the operations below them, and a conclusion that rests on two witnesses keeps its value and changes its cause when one goes. Which alternative is right is the consumer's decision.
- **Evidence can be withdrawn** with `withdraw` and restored with `reinstate`. The record stays, and `Session::observed` lists every tick at which something was observed, with the value and whether it still counts.

`status` gives a value or what is missing, `pending` lists everything that waits at a tick, and `blockers` follows a wait to where it starts.

Waiting costs nothing while nothing changes. With a million operations pending, a tick without news took 0.2 µs, and an observation that completed a chain of ten took 57 µs. These are medians of synthetic steps. [Measure it yourself](performance.md#waiting-and-learning).

### Conclusions that rest on absence

"The release can go out, because nothing blocks it." Then somebody reports a blocker, which has no connection to the release. The [blockers example](../examples/blockers.rs) does that:

```sh
cargo run --example blockers --features compute
```

- **`topics`** says where an occurrence is found, by its declaration and its uses: an open issue under "blocks release 7", or a use under "refers to node 3".
- **`watches`** says which topics an operation depends on, whether or not anything is there.
- **`call.found(topic)`** lists the occurrences under it by ascending ID. An empty list is an answer. None means that the operation does not watch that topic.
- **`Wait::Topic`** names a topic that keeps an operation waiting, for something to appear there or to go.

What was found is part of the cause, also if that was nothing. A commit that adds, changes or removes an occurrence under a topic asks everyone who watches it again, and what follows from them. Nobody else is examined. Each tick is asked about its own graph, so this also holds for [learned graphs](#operations-that-edit-the-graph) and a corrected past.

An operation sees which occurrences there are and what they declare, not their results. Whether an issue is open is therefore a property in the example, and closing it is a commit. Each occurrence found counts as a read. The topics are found by calling `topics` for each occurrence once and then for those that change.

### Loops and absent things

The [clinics example](../examples/clinics.rs) asks how far each of six towns is from the next clinic. The roads form a loop, and at first there is no clinic at all.

```sh
cargo run --example clinics --features compute
```

- **Wait for something that is nowhere yet.** [Watch a topic](#conclusions-that-rest-on-absence). If you need the results of its members as well, keep a register: one occurrence with a use for each member, which waits while it is empty. The commit that declares a member then also adds it to the register. The engine cannot notice a member that was left out.
- **Let a loop come to rest.** Give the uses that close it a delay of one tick and [`Dependence::Value`](#values-and-evidence), then call `observe` without observations until every value equals the one at the tick before. Every later tick would be the same. With a longer delay, all ticks back to the longest delay have to be equal. That a tick ran nothing does not prove it, because a loop that swings between two states finds both remembered. `Dependence::History` gives the same values, but the loop runs at every tick, because each round adds to its history.
- **Take back what a loop built on.** `revise` looks at every tick again from the start of the loop. So no member goes on supporting itself after the clinic it relied on has closed, which a loop that only continues from its last values would get wrong.

A loop need not come to rest. Bound the number of ticks yourself, and [the work of each](#what-a-call-may-spend) with a budget.

## Operations that edit the graph

A consumer whose operations learn implements `Evolve` as well and runs an `Evolution` in place of a `Session`. Some occurrences are editors. What an editor's result proposes becomes a commit, and the next tick runs on it.

The [learning example](../examples/learning.rs) counts which word follows which, unlearns a misheard word and resumes:

```sh
cargo run --locked -p knotrail --example learning --all-features
```

The [supply chain example](../examples/supply_chain.rs) has nothing to do with machine learning. A failed delivery makes a buyer sign a second supplier. The report turns out to be wrong, and the contract that followed from it disappears from every later day:

```sh
cargo run --locked -p knotrail --example supply_chain --all-features
```

- **Edits never reach back.** Each tick keeps the commit it ran on, so earlier results stay what they were. A use that reads a tick before its target existed gets `BeforeStart`.
- **The past can change.** Replace an earlier result with `intervene`, or start from another commit with `rebase`. From there on graphs are derived again as long as one comes out different from before, or a result that proposes edits is in doubt. The others stay as they were learned, and only results that this affects run. So neither call [checks every learned graph](#when-a-result-was-found-to-be-wrong).
- **Learned graphs are derived data.** With the same operations, the first commit and the evidence give the same commits every time. `Sessions` saves the commits in the same transaction, and opening takes them from the repository. One that is missing is derived again.
- **A saved evolution has one name.** Under another one, or in another repository, saving it is refused as `Error::Stale`. To go on beside it, start another evolution and tell it the same. Results with the same cause and equal graphs are shared.
- **Two results for one cause mean that an operation broke its contract.** The save that meets both cannot say which one is wrong, so it keeps neither, and every session that had one computes it again. Nobody is told, and this is no refutation: an evolution that learned from either is not in doubt. Nothing in the file remembers it. If the broken operation runs again and saves first, others can take its value until a save meets the right one. v0.9.0 puts the newer one in the place of the other. An old checkpoint that nobody refuted can bring its wrong value back as well. To find such an operation and mend what was learned from it, take [all of these steps](#if-you-do-not-trust-the-saved-results). Verifying old checkpoints alone is not enough. What counts is the identity of a value: a codec may write the same value in different bytes.
- **All or nothing.** An edit that does not apply refuses the whole call, and the evolution stays as it was. Undoing costs time for what changed, not for what is held.
- **Rivals have an order.** All edits of a tick form one commit, in ascending order of the occurrences that proposed them. If two replace the same row, the later one stands. A consumer that wants another policy lets one operation decide for both.
- **Try it first.** `Evolution::probe` takes everything back at the end, later graphs included.
- **Branches merge as graphs.** Two learned graphs can be merged like any commits, and an evolution can start from the result or be rebased onto it. Their evidence is not merged. If another process has corrected the past meanwhile, a merge can be [refused because commits are gone](ordered2.md#a-conflict-that-is-none).

`observe`, `intervene` and `rebase` return the commits they prepared. Publish them to a `Repository` to keep the learned graph itself. After a change to the past they belong on a new branch.

Editors run at every tick even on demand, because the next graph depends on them. The consumer chooses the IDs of whatever it adds. `Session` never applies proposed edits.

**Measured** on synthetic graphs where every tick changes one edge and an edit reaches at most nine others. A correction in the middle changes what was learned there, so the graph of every later tick is derived again. Single runs on an Apple laptop with 128 GB:

| Occurrences | Ticks | Median tick, ms | Correct the last tick, ms | Correct the middle | Peak memory |
|---:|---:|---:|---:|---|---:|
| 1,000,000 | 10,000 | 0.15 | 0.05 | 5,000 graphs in 0.48 s | 3.7 GB |
| 1,000,000 | 100,000 | 0.13 | 0.06 | 50,000 graphs in 5.1 s | 5.0 GB |
| 10,000,000 | 1,000 | 0.18 | 0.07 | 500 graphs in 0.08 s | 34 GB |
| 100,000 | 1,000,000 | 0.14 | 0.10 | 500,000 graphs in 37 s | 16 GB |

The last two shared the machine with other work. A correction that no editor reads took under 0.1 ms at every size, because later graphs are not visited. The first tick computes everything: 7 s at a million occurrences and 160 s at ten million on the busy machine.

## Memory and restarts

- `Options::remembered` bounds superseded results in bytes. The consumer reports value sizes through `size`.
- `release` drops results before a tick. They run again if something needs them. It looks at every occurrence each time, so call it for many ticks at once.
- **Resuming and releasing leave results in doubt, and a change does not make up for that.** With `Evaluation::Eager` a session or an evolution computes what the change affects, and at a new tick also what is still in doubt there. Whatever else is in doubt in the past waits until something needs it, or for `settle`.
- `Sessions` saves a session in the [repository of its graphs](#saving-in-the-repository).
- **`Sessions` needs a limit in bytes that suits your workload.** See [how large it should be](performance.md#how-large-the-limit-on-saved-results-should-be). It bounds the saved results and what opening reads of them, not the memory of a running session.

### Opening without asking the consumer

A session has to know who reads an earlier tick, who has a topic and who watches one. Without help it asks about every occurrence when it opens. A **`DeclaredIndex`** keeps the answers for one graph and one `version`. Make one with `build`, admit it to the store and name it in `Options::index`:

```rust
let index = DeclaredIndex::build(&ops, &graph)?.admit(&mut store)?;
let graph = Graph::open(&store, tip)?;
let options = Options { index: Some(index), ..Options::DEFAULT };
let session = Session::new(ops, &graph, options)?; // asks about no occurrence
```

- **`follow` gives the index of an edited graph** at the cost of what was edited. It is the same one, bit for bit, as `build` gives.
- An index that is missing, or that describes another graph or another `version`, is not used. Then opening asks about everything, as without one. `Session::is_indexed` tells which it was. With `Options::needs_index` opening is refused instead, and `Refusal::Unindexed` says why: no index was named, it is lost or damaged, or it describes another graph or version. Opening reads only the root of the index, so damage further down shows later.
- **`version` has to cover `delay`, `topics` and `watches`.** Before an operation runs, the engine asks for them again and compares. A difference is refused as `Redeclared`: the operations changed and their version did not. A result that is found and does not run is not compared. `check` compares it.
- The index holds the longest delay of an occurrence. If two of its uses exchange their delays without a new `version`, that is not noticed here.
- If a part of the index is damaged, a call that needs it is refused and changes nothing. `Session::forget_index` goes on without the index. An `Evolution` has no such call: resume it without one.
- For an `Evolution` the index is that of the commit it starts from. The engine still asks `is_editor` about every occurrence.
- **Resuming puts everything in doubt without a list.** The graph lists the occurrences once a call goes through all of them: `settle`, or a new tick with `Evaluation::Eager`. On demand the first tick of a graph costs nothing for each occurrence either.
- Once results at the last tick hold, the next tick starts from those who read an earlier one. The session takes them from the index the first time, which costs as much as there are such readers.

An **`OrderIndex`** keeps what [stopping early](#stopping-where-values-stay-the-same) needs: a height for each occurrence and whether its provenance is needed. `follow` changes it as an edit changes it in memory. `audit` checks every height against the graph. **`skip_provenance` does not read it yet** and still looks at every use.

Both go into segments like those of a graph, and neither is history: compaction leaves them out, and `extract` copies one so that it can be kept. `Sessions::save_index` keeps a `DeclaredIndex` for a session, and compaction then keeps it too. An `OrderIndex` is not stored by itself yet. See [their bytes](ordered2-format.md#indexes) and [their size](performance.md#indexes-beside-a-graph).

### Saving in the repository

`Sessions` holds the codec and one limit in bytes. `save` and `save_evolution` write to a `Repository`, and `open` and `open_evolution` go on from there:

- **One transaction has it all:** the new entries of [the log](#the-log), the commits that an evolution learned, a branch that moves with the session, and the end of every result that is in doubt now. A stop leaves the state before or after it. The commit that a session began with has to be published before, or the save is refused as `Failed::Unpublished`, which names it.
- **A save is as durable as the repository.** With `Durability::System`, a loss of power on macOS can undo a save that was acknowledged. `Durability::Device` prevents that, and is what `Archive` always did up to v0.8. Take it if you come from there.
- **A saved session or evolution keeps its name.** Saving it under a second one is refused as `Error::Stale`.
- **What was settled is settled after opening,** with the same values and the same logical cost of later calls. What the limit dropped is `Status::Lost` until it is found by its cause or computed, which is no logical work of a call. The limit drops results that hold nowhere first, then those whose last tick is earliest.
- **Losing a result costs time.** A damaged one is not used. If a row that says where a result holds is gone, or the count of these rows does not fit, then none of the rows of that session is used at the next opening, and results are found by cause or computed. `Sessions::rejected` counts only the damaged results and rows that were met. It stays 0 when something is missing or the count does not fit, and nothing else says so at opening. `tables::audit` finds it. A damaged log is refused.
- **Damaged results do not block a save,** unless a result was found to be wrong before and the count of the results is lost or does not match them any more. Then [the save is refused](#when-a-save-is-refused-because-of-suspect-results). If damage is in its way, the save begins again by itself and drops the results of all sessions, which are found by cause or computed again. A session that took some of them gives up the results that it holds then, so they are in doubt until the next `settle` or `demand`. What was observed, the log and the checkpoints stay. It does so only if SQLite finds nothing else wrong in the whole file. Otherwise the save is refused as `Failed::File` and writes nothing, and so is `forget_results`. **From then on nothing at all may be written to the file, compactions included, by any process.** The open `Repository` refuses every write from there on. Another process, or one opened anew, does not know of it. **Damage that no save meets can stay in the file.** It costs time only. `tables::audit` names it, and `Sessions::forget_results` with a save of each session after it cures it. `tables::save` works in your transaction and cannot begin again: after `Failed::Derived` roll back, call `forget_results` and save again.
- **The first save after opening reads the whole log, and those after it a part.** If an entry is missing, out of order or damaged, the save is refused, because nobody could open the session. A save that goes on notices what it writes over, once [the pages of the file are known](session-format.md#when-the-pages-are-known), and finds other damage to old entries before the log has grown by a third. If another process saves in turn, each save reads everything. The [format](session-format.md) says when else, what is noticed when, and what happens to a lost row of a tick.
- **A save never moves a saved tick to another commit unless a new entry explains it.** It is refused as `Failed::Moved` and writes nothing. A correction explains the ticks after its own, `revise_from` those from its first one on, and `rebase` all. An observation explains none. If the methods differ from the saved ones and the row of a tick is lost, nothing can be compared, and an evolution is refused as `Failed::Tick` or `Failed::Ticks`. An evolution begun anew can be saved under a name that is free.
- **If somebody else saved the session since, the save is refused** as `Error::Stale` and writes nothing. Open it again. `look` tells the number of entries and the digest of the last one without opening it.
- **The first tick after opening costs what it costs without a stop.** With 100,000 occurrences, of which 1,000 read an earlier tick, a tick and the demand for one result asked the consumer about 10,019 uses either way. After losing one result, half of them or all, it was 10,025, once. The tick puts everything in doubt that rests on somebody who reads an earlier tick, and what is asked for then runs again if its result is not found.
- **Ticks that were observed after the last save are gone** when a process stops. Observe them again from `Session::ticks` on.
- **A save writes only what is new:** entries, rows and results. `written` counts them and their bytes, and `with_most_written` refuses a save that would write more. The file then stays as it was, and the session can be saved again. A save that had to drop damaged results writes those of its session anew, and they count too. What SQLite adds for its own pages and log is not in the count, and neither are the commits. `Commit::segment` gives the size of one before it is published.
- **A result that found no room is not tried again by the session that runs.** Whoever opens the session next finds it missing, computes it if it is needed, and saves it if there is room.
- **A result that a correction replaced before the first save is not saved.** If the correction is taken back after opening, it runs again.
- `save_index` names the `DeclaredIndex` to open with. It has to describe the commit of the first tick. If it is lost, opening does without it, which costs time, or is refused if `needs_index` is set. **A session that runs with it needs it.** If its store reads on use and the index cannot be found, it is refused as `Error::Incomplete` until it is opened again.
- **Opening reads the whole log and every row of the session.** So it takes time with the size of what was saved, also if little of it stays in memory. It makes the values of the ticks that [`Options::held_ticks`](#limits-on-memory) keeps. Reading only what a call needs is not done yet.
- **The limit in bytes also decides what opening costs,** in time and in memory. Opening reads the row of every saved result that this limit let stay, so without a limit it grows with the history. Results that were dropped are computed again when a correction reaches them, so a small limit costs work there. It never changes an answer.

### The log

**A session notes what it was told.** Each accepted `observe`, `intervene`, `withdraw`, `reinstate`, `revise` and `rebase` is one entry, with the commit for the next tick after it. Refused calls, probes and calls that only compute leave none. Everything else follows from the entries, the graphs and your operations.

```rust,ignore
let (mut log, saved) = Log::of(lineage, "learner", &codec, evolution.session())?;
evolution.hand_over(saved)?;
// Later, with what was told since.
let saved = log.add(&codec, evolution.session())?;
evolution.hand_over(saved)?;
// In another process.
let evolution = log.evolution(operations, &codec, &mut store, options, budget)?;
```

- **Saving has two steps,** because a transaction can fail. The session keeps its entries until `hand_over`. If that is left out, the next save is refused as `Stale`, and nothing is lost.
- **Values are not kept twice.** Entries share them with the evidence. A session that is never saved keeps all of them all the same, also replacements that no longer hold.
- **`Log::until`** gives the log as it was after any entry, so what was believed then can be worked out again, with the same code. Another version of the operations, of the codec or of the numerical rules is refused and named.
- **Making a session again computes only what learning needs.** Settle it, or go on. The budget for it is apart from the one in the options, and covers all of it. If a call leads to another commit than the entry names, that is refused with both. Each call is followed as it came, so a history with many corrections of a distant past costs that much again.
- **`compute::tables`** has functions that keep the log in SQLite, in a transaction of yours: `create`, `save`, `look`, `load`, `tick` and `audit`. A save writes the new entries, the rows of ticks that changed and one row for the session. After `revise` that can be the rows of all ticks, because each names its commit.

[Every byte](session-format.md) is described apart. With values of 8 bytes, a tick with two observations takes 138 bytes in the log and 80 in its row, and a replacement 107 in the log. That a tick learned adds nothing to that, since every entry names a commit. The commit itself is stored with the graph.

#### Checkpoints

With only the log, everything that learning needs runs again after opening. A **checkpoint** holds the commit of every tick and the results that later ticks can still read, so that a session goes on from there.

```rust,ignore
let checkpoint = evolution.checkpoint(&store, &codec)?;      // after a save was handed over
let saved = tables::save(&tx, &lineage, "learner", &codec, evolution.session(), None)?;
tables::keep(&tx, &lineage, "learner", &checkpoint)?;        // in the same transaction
// Anywhere, also while the session goes on learning. `entry` is the one that names it.
let receipt = log.verify_evolution(entry, operations, &codec, &mut store, options, budget)?;
// Back in the session. The next save makes it count.
evolution.admit(&receipt)?;
```

- **Making one costs its reach, not the history.** It computes only what is in doubt there, under the budget of the options, and can be refused by it as `settle` can.
- **Nobody goes on from one that was not verified.** Verifying computes the same again from the last checkpoint that counts, or from the beginning, and compares every result and every commit in it. Its contract, its number of ticks and what it stands and builds on are compared with the log when it is attached or loaded. It either gives a receipt, which says that all is the same or names the first difference, or it is refused and says nothing. Then try again.
- **Verifying an `Evolution` does not check the graphs before the checkpoint that it starts from.** Those count by the receipt of that one, and it only looks whether the repository lists them. `knotrail audit` reads and compares all. If a tick from before is needed after all, verifying begins again with all of them, and each attempt has the whole budget. So physical work can be up to twice as much as the budget allows.
- **One that is lost costs only itself.** A checkpoint has the commits since the last one that counts. If the process ends before its bytes are kept, or nobody verifies it, the next one does not build on it. If one that counts is lost later, those that build on it can still be verified, but nobody goes on from them. A session that was made again after that makes its next one whole. One that runs on does not know of the loss, and every later one that builds on the lost one is useless for going on. `tables::audit` and `Log::serving` say so: `lost` names those that count and are gone, `stranded` those that build on them, and `goes_on_from` the one that opening would use. Then call `whole_checkpoint`.
- **A session that runs for days should make a whole checkpoint now and then.** Each checkpoint otherwise builds on the one before. If one row in that chain is lost, all behind it are useless for going on, and a whole one starts a new chain. The engine has no schedule for it and never makes one in a running session by itself. A whole one repeats the commits of all ticks, 40 bytes for each run of ticks on one commit. It does not make opening cheaper: that takes over the results of every checkpoint that counts, so its cost grows with their number. In the test that was about 80 calls of the consumer for each with an evolution, and 12 without. So do not make them more often than you need.
- **A receipt is trusted.** Whoever can write the file can write one. It guards against faults and not against forgery. What it says in `from` is taken on its word, and with it which other checkpoints lose their authority if that one is found different. The bytes of `Receipt::encode` carry no digest. If you take them to another process, protect them on the way.
- **Whatever changes a tick before it makes it void for good,** also if the change is taken back. A receipt for it is then refused as `Unadmitted::Void`.
- **A checkpoint is of use only under the [methods](#which-method-made-a-result) that it was made under.** Under others opening starts from an earlier one or from the beginning, and a new checkpoint does not build on it. Verifying it is refused as `Unmade::OtherMethods` and gives no receipt, because a difference would say nothing about it. `Serving::other_methods` names them.
- **A receipt that finds a difference takes the authority away,** also from those that were confirmed from that checkpoint. The session gives up all its results and computes them again when they are needed, since the receipt names only the first one that is wrong. The save with that receipt drops every saved result in the repository, for all sessions, because they share results by their cause. Another session that is running hears of it at its next save, or earlier when it looks for a saved result, and gives up what it holds. Until then it can still show such a result, and so can whoever opens a session between `admit` and that save. **The graphs of an evolution stay,** also if they were learned from something wrong. So it is in doubt from then on, and [has to learn again](#when-a-result-was-found-to-be-wrong).
- **`Log::session` and `Log::evolution` start from the last one that counts.** Nothing before it runs. Reading or changing an earlier tick computes what it needs from the log, from the last checkpoint before that tick that counts. A checkpoint that is lost or damaged is passed over. After a refutation, save a session that was made from its log once before you make a checkpoint of it, because one that its first save writes does not count. That costs only computation, unless an operation can no longer run for an old tick and its saved results are gone too. Then that tick stays lost and `settle` is refused, while the session still opens and goes on as far as nothing reads that tick.
- **`Status::Lost` says that a result is not here yet.** `status` gives it for whatever the session had before it was made again and has not computed since. `value`, `cause` and `provenance` are None there, and only `status` tells that from a result that there is not. `demand` brings it back. After opening, **`status` can also say it of an id that the graph of that tick never had,** because opening asks about no occurrence. `demand` then refuses that id by name.
- **`settle` leaves what is lost before the checkpoint,** so it costs the ticks since then and not the whole past. Without a checkpoint it computes everything. It does lost ticks one after another and keeps each, so under a limit on restoring you call it again until it is done, if the limit is enough for one tick.

- **What was released stays given up, also if the opening itself had to establish it,** from a checkpoint or because graphs are learned again after a row of a tick was lost. After opening, such a result is in doubt, and whoever needs it pays for it as in a session that never stopped. Nothing runs for it if its cause can be found out. **If an operation refuses, perhaps because it is gone, the released results of the checkpoint are taken as they are,** so that the session can go on. The call pays one operation for each of them, without its reads and its own cost, and for what it had tried before. This holds as long as the checkpoint counts. If nobody can tell what was in doubt, as after `forget_results` or a recovery, what the opening established is not charged again. Under another method the opening pays for what it learns again and later calls for the rest, all of it once, also if some of it was released before, and [`Session::owes`] is true. A file that only v0.9.0 wrote does not say what was in doubt. If v0.9.0 dropped any result of it for want of room, all that has no row costs what it does there, which is nothing, although some of it can have been released. [`Session::owes`] does not tell that.

**What goes on from a checkpoint answers and refuses as one that never stopped.** What it lacks and the other one still has, for example results before the checkpoint, is restored by the call that needs it. That is no logical work of the call: `Spent::restoring` counts it apart, and `Options::restoring` bounds it for each call. A call that needs more is refused as `Measure::Restoring` and changes nothing. The same holds for a session made from the whole log. **Settle before the last save.** A result that was in doubt there counts as lost afterwards, because nothing in the log says that it was never computed.

**Not done:** results behind the last checkpoint and those before its reach are not kept, so they are lost until something computes them. Opening takes over the results of every checkpoint that counts, also of old ones. A call other than `settle` that is refused by the limit on restoring keeps nothing. Opening still reads every entry. There is no cut, which would take the entries before a checkpoint away. There is no call for an observation that arrives late, and none that takes over a session under another contract. The logical limit of a call is stored, and making a session again does not hold the call to it. A commit is compared after each call and for the next tick, and for all others with the rows of ticks, if the log comes from `tables::load`. These count only if all of them are there and are those of the last save. **With them an earlier learned graph that comes out differently,** for example under other [methods](#which-method-made-a-result), is refused as `Unmade::OtherCommit` when the log is made into an evolution, as when it is opened. Without them, also after `Log::read`, that can stay unnoticed there if the last one is the same. **A save over the same name then notices it** and is refused as `Failed::Moved`, with the tick and both commits. If a row is missing, it is refused as `Failed::Tick` or `Failed::Ticks` when the methods differ.

### When a result was found to be wrong

**One session can hand wrong results to another.** The sessions of a repository share results by their cause, and the cause has the `version` of the operations in it. If an operation gives something else under the same version, another session can take over what it saved, although its own operations are right. The engine cannot notice that by itself, and `knotrail audit` does not show it. So verify checkpoints, in another process and with operations that you trust. If you have a reason to doubt what is saved, [more is needed](#if-you-do-not-trust-the-saved-results).

**Wrong results under the name of right ones reach others, also if nothing was ever refuted.** An identity is trusted: whoever computes with a wrong operation under the version of the right one is believed. So an operation that changes needs a new `version`, each time.

A receipt with a difference that is admitted and saved is a **refutation**. It counts for the whole repository, since all sessions there share results, and no restart forgets it. A file in which v0.9.0 saved one opens with the doubt too. A session without learning gives up what it held and computes it again. An evolution can have learned graphs from a wrong result, and nothing in the graphs shows that. So **every evolution of the repository is in doubt then,** also one that has nothing to do with it. Unrelated runs belong in repositories of their own.

`Evolution::trust` says how it stands. While it is `Trust::Doubtful`, the evolution can be read, explained and saved, and every change is refused as `Refusal::Doubtful`. Two cases differ:

- **The code was right and one run of it was not,** for example because of a fault of the machine, or a build that was not the one that its `version` names. Run the right one again, under the same version, and learn everything again as below. If nothing was refuted yet, begin with [these steps](#if-you-do-not-trust-the-saved-results).
- **The operation itself has to change.** Then it needs a new `version`, and a saved evolution does not open under another one. Begin a new evolution from the same first commit under a new name, with `Sessions::begin_evolution` as said below, and tell it the observations and corrections from `Log::entries`. Since the version is in every cause, it never finds a result of the old one. This way is open in the first case too.

**Three things are not the same.** To *forget* discards computed results, and they are computed again. To *refute* establishes that something was computed wrongly. To *unlearn* means to consider again what was learned from it. **Forgetting a result does not undo what was learned from it.** So if you do not trust the saved results, follow [all the steps below](#if-you-do-not-trust-the-saved-results).

Learning again goes like this:

```rust,ignore
loop {
    let relearned = evolution.learn_again(&mut store)?;        // as far as the budget reaches
    if relearned.is_complete() {
        break;
    }
    if relearned.done == relearned.ticks {
        return Err(misplaced(relearned.misplaced));            // see below
    }
}
sessions.save_evolution(&mut repository, name, &mut evolution)?; // only this makes it count
```

- **Nothing of it counts before that save.** A program that ends earlier begins again with the next one, and the evolution is in doubt until then. The save also keeps the old graphs, on a branch whose name begins with `knotrail/replaced/`.
- **A call that is too small for one tick** is refused as `Refusal::NoProgress` with what it needs at least. Give it more.
- **The save can say no.** `Failed::Refuted`: another result was found to be wrong meanwhile, and nothing was written. `Failed::Superseded`: evidence and results were saved, and what was learned again does not count, for the same reason. After both, learn again once more.
- **Evidence without a place.** `Relearned::misplaced` names observations and replacements for occurrences that only the wrong graphs had. While there is one, learning again cannot complete. `Evolution::begin_again` starts over with corrections, for example without a replacement. An observation cannot be taken out of a log. The evolution then stays readable and in doubt, and [`Sessions::begin_corrected`](#when-evidence-has-no-place-any-more) begins another one without it.
- **Learned again does not mean right.** If the operation is still broken, the graphs are wrong again. Verify a checkpoint in another process afterwards.
- **A new evolution** in a repository that has a refutation needs `Sessions::begin_evolution` before its first tick. Without it nobody knows what it took over, and it is in doubt from its first save on. After its first tick the call is refused as `Error::Unsupported`.
- **Damage to saved results can be noticed later.** After a refutation they are compared with their count when somebody can have written. If one changes in the file without a write through SQLite, for example on a failing disk, the next such comparison finds it, or its own digest when it is read. `knotrail audit` compares all of them.
- **Move every process to v0.10.2 or later before anything else is written after a refutation.** Otherwise another evolution can learn wrong graphs without a word, see the next point. v0.9.0 does not know of the doubt. It opens such an evolution and lets it go on learning from the graphs in question. This version finds it in doubt again afterwards, uses no shared result that v0.9.0 wrote since, and [refuses to save](#when-a-save-is-refused-because-of-suspect-results) until they are dropped.
- **v0.10.0 and v0.10.1 could share results of an evolution in doubt.** The save that found the doubt still shared what the evolution held. That was its first one, if another refutation had come since `Sessions::begin_evolution`, or if that was never called. If its operations were wrong, any other evolution of the repository could take these results and learn wrong graphs, while its `trust` was `Unquestioned`. `knotrail audit` does not show it. This version shares nothing of such an evolution. Where v0.10.0 or v0.10.1 dropped the results after a refutation, it uses none of those that are there now, and [refuses to save](#when-a-save-is-refused-because-of-suspect-results) until you drop them. **That mends no graph that was learned from them:** take [the steps below](#if-you-do-not-trust-the-saved-results) for every evolution of such a repository. **If v0.10.0 or v0.10.1 writes again into a file whose results this version has dropped, nothing in the file may show it.** Two saves there of a new evolution with a broken operation are enough. Then its results are used, no save is refused, `Repository::has_suspect_results` is false, the audit says nothing, and an evolution with the right operations can learn wrong graphs from them. If that can have happened, take the steps below as well.
- **Whoever computes with a wrong operation under the version of the right one is believed,** with a refutation or without one. An evolution begun after the refutation shares its results, and so does a session without learning, and others can learn from them. A refutation names a place and no operation, so no save can hold back the results of that one. That is the limit of trusting an identity. **So an operation that changes needs a new `version`,** and a program with a broken one has to be stopped before anything is mended.

**If such an evolution cannot even be opened,** because a row of a tick is lost as well, it cannot learn again either. Opening derives the graphs again then. With the repaired operations they come out differently from the ones that were saved, so it is refused as `Unmade::OtherCommit`, or as `Refusal::Stranded` if something was observed that only the wrong graphs had a place for. The way out is [`Sessions::begin_corrected`](#when-evidence-has-no-place-any-more), which reads the log and none of these rows. Give it an empty list first. If anything has no place, it says what, and then you decide whether to name it.

**If the save is refused as `Failed::Refuted` every time** although nothing else is found to be wrong, the file has lost which refutations there are, for example after parts of an older copy were put into it. Learning again cannot complete there, and `Sessions::begin_evolution` is refused too. Make a new repository, begin the evolution there from the same first commit, and tell it what `Log::entries` has. So never put single tables or rows of one copy into another: the refutation can then be gone without a trace.

A graph that somebody built by hand from results in doubt is not found by any of this. How it works is in [the design](doubted-learning.md).

### If you do not trust the saved results

Perhaps an operation gave something else under the same version for a while, or the machine had a fault. An evolution can have learned from a wrong result, whether one was found or not. These steps find out and mend it. **They need all of the steps, in this order, for every evolution and every session of the repository.** They share results, and so does a session that does not learn.

**You have to know the names of all of them.** No call lists the names under which evolutions and sessions were saved. **If you cannot name everything that is in the repository, the recovery cannot be guaranteed to be complete:** one that was left out can still hold wrong graphs or values, and hand them to the others again.

**Before you begin,** stop every program that runs the broken operation, and do not start it again: one that saves once more afterwards can make the others wrong again. Close everything that uses the repository, and make a copy of the file and its packs. The steps open the evolutions with the right operations under the version that they were saved with. If the operation gets a new `version`, which is better from then on, nothing that was saved opens under it, and these steps cannot be taken. That holds for every evolution and session with that operation, also for the innocent ones. Begin new ones then, [as said above](#when-a-result-was-found-to-be-wrong). The old ones stay in the file, are not mended, and are not to be used.

In the example `every_evolution` has the names that you saved them under. `right()` makes the operations that you trust, and `options` and `budget` are those that you work with, as large as the longest history needs. The calls have several types of error, which the example does not tell apart.

```rust,ignore
for name in every_evolution {
    // 1. Drop what is saved, while nothing is open.
    sessions.forget_results(&mut repository)?;
    // 2. Open it with the right operations.
    let mut e = sessions.open_evolution(&repository, name, right(), &mut store, options.clone())?.ok_or(Error::Missing)?;
    if e.trust() == Trust::Unquestioned {
        // 3. Before anything is saved, verify every checkpoint that is not void, the oldest first, up to the first finding.
        let log = sessions.log(&repository, name)?.ok_or(Error::Missing)?;
        for standing in log.standings()?.iter().filter(|one| !one.is_void) {
            let receipt = log.verify_evolution(standing.entry, right(), &codec, &mut store, options.clone(), budget.clone())?;
            e.admit(&receipt)?;
            if receipt.finding.is_some() {
                break;
            }
        }
        sessions.save_evolution(&mut repository, name, &mut e)?; // the doubt outlives the process
    }
    if e.trust() == Trust::Unquestioned {
        // 4. Compute it again.
        e.settle(&store)?;
        sessions.save_evolution(&mut repository, name, &mut e)?;
        // 5. Make a checkpoint of now, also if there are older ones, and verify that one.
        let now = e.checkpoint(&store, &codec)?;
        sessions.save_evolution_checkpoint(&mut repository, name, &mut e, &now)?;
        let log = sessions.log(&repository, name)?.ok_or(Error::Missing)?;
        let entry = log.standings()?.last().ok_or(Error::Missing)?.entry;
        let receipt = log.verify_evolution(entry, right(), &codec, &mut store, options.clone(), budget.clone())?;
        e.admit(&receipt)?;
        sessions.save_evolution(&mut repository, name, &mut e)?;
    }
    // 6. If there was a finding, or it was in doubt already, learn again.
    if e.trust() == Trust::Doubtful {
        learn_all_again(&mut e, &mut store)?; // until it is complete, see below
        sessions.save_evolution(&mut repository, name, &mut e)?;
    }
}
// Every session that does not learn comes here, see below.
// 7. Open each evolution once more. Whoever is in doubt learns again and is saved, until none is.
```

- **`learn_all_again` is the loop** that calls `learn_again` in [the section before this one](#when-a-result-was-found-to-be-wrong).
- **The example stops at the first error,** and those after it are not mended then. If one cannot be learned again, note it, go on with the others, and see [when evidence has no place any more](#when-evidence-has-no-place-any-more).
- **Void checkpoints are left out,** since nothing uses one any more, and a receipt for one is refused.
- **One without a tick has nothing to mend.** Leave it out, since step 5 refuses it as `Error::Unsupported`.
- **Use no evolution and no session before all steps of all of them are through,** step 7 included, also not one whose own steps are done. One whose steps are not done can still hold wrong graphs or values, and save them again.
- **If you had to stop, or the program ended, begin again with the first name.** That is safe after every step.
- **Step 3 comes before the first save.** A checkpoint that the broken operation confirmed counts until it is verified again. A save before that shares its wrong values, and any other one can learn wrong graphs from them without a word.
- **Take one after another, and drop the results before each.** Nothing else may be open then. This version notices that they were dropped. In v0.10.1 and before a running session does not, and its next save can write them back.
- **Step 7 is needed** because a finding in a later one puts those in doubt again that were done before.
- **Without step 1 a wrong result can stay.** Verifying computes from the evidence and compares graphs and what the checkpoint holds. If the wrong result changed neither, nothing is found, and its value is served as before.
- **Without step 5 wrong graphs can stay.** If every checkpoint is from before the wrong result was taken, each of them is right and is confirmed. Nothing is in doubt then, and the ticks after the last one were looked at by nobody.
- **If learning again is refused as `Refusal::NoProgress`,** give it a larger budget and go on.
- **A session that does not learn has no graphs to learn again.** If it has no checkpoint, `forget_results`, `Sessions::open`, `settle` and `Sessions::save` are enough. If it has one, a checkpoint that the broken operation made and confirmed brings its values back, and `settle` does not compute them again. So after opening also verify each that is not void with `Log::verify_session`, the oldest first, and admit the receipts up to the first finding. Then settle and save. **Do this before step 7:** a finding here puts every evolution in doubt too.
- **That nothing was found in one evolution says nothing about the others.**

[These tests](../tests/untrusted_results.rs) make all of these calls, and show what stays wrong if step 1 or step 5 is left out, or if step 3 comes after the first save. They also end after each call and begin again. For graphs that v0.10.0 learned wrongly with `held_ticks` there are [steps of their own](#graphs-that-v0100-learned-wrongly-under-a-limit): there the results were right.

### When a save is refused because of suspect results

`Failed::Suspect` means this: a result was found to be wrong in this repository, and after that an older version wrote results that can be wrong too. Nothing in the file tells which. **They can be the only copy there is, if their operation is gone, so this version neither uses them nor drops them by itself.** It writes nothing into that file until you say that they can go.

**Nothing is lost by the refusal.** The file is as it was, and the session or evolution still has all that it was told. So do not end the program:

1. **Copy the file and its packs.** v0.10.1 can read all the old values in the copy. This version does not show them.
2. **Drop the results:** call `Sessions::forget_results`, from this program or another one, or run `knotrail forget-results REPOSITORY`, which says first what it does. Logs, observations, graphs and checkpoints stay.
3. **Save again.** The same session or evolution is saved now, with all of it.
4. **Then take [the steps above](#if-you-do-not-trust-the-saved-results)** for all of them. Others can have learned from these results, and dropping them mends no graph.

What else there is to know:

- **Ask before a long run:** `Repository::has_suspect_results` answers for a file without opening it to write, and `knotrail audit` says the same sentence in `results`. Whoever upgrades should ask once for each repository, and make a copy first in any case.
- **It can happen after v0.9.0 too.** v0.9.0 knows nothing of refutations. If one was saved and v0.9.0 has written results since, nobody can tell what it put back.
- **It can also be damage.** If something was found to be wrong and the count of the results is lost or does not match them, the save is refused in the same way. If nobody can read whether something was found to be wrong, it is refused as well.
- **A repository in which nothing was found to be wrong is never refused for this,** whichever versions wrote into it.
- **Reading goes on as before.** Sessions open, answer and compute, and nothing is shared. Compaction, `Repository::backup`, publishing and `Sessions::save_index` work, and the results stay in both files.
- **If the table of refutations itself is damaged, saving and `forget_results` are refused** as `Failed::File`. `Repository::recover` then makes a new repository with all evidence, checkpoints and learned graphs. Saved results are computed again, and what was in doubt stays in doubt. The library has this call, and the command line does not.
- **`Repository::recover` leaves all saved results out of the new file.** Keep the original if operations are gone.

**Three things still drop results that you did not name.** If operations are gone, keep a copy, since no error tells you of any of them:

- **A result that is found to be wrong by this version** drops all shared results with the save that says so, as in every version. Any of them can rest on it.
- **The limit in bytes** that `Sessions::of` is given ends some when there are more.
- **The repair of damaged tables.** If a save meets rows that are out of order while the count still fits the results, it drops all results of all sessions and answers `Ok`, also after something was found to be wrong. [What a save repairs](#saving-in-the-repository).

### When evidence has no place any more

An evolution that learns again can have been told something about an occurrence that only the wrong graphs had. The right ones have no place for that, and nothing can be taken out of a log. So it stays doubtful: it can be read and saved, and not changed. The way out is a **corrected evolution** under another name, from the same evidence without what has no place:

```rust,ignore
let relearned = evolution.learn_again(&mut store)?;            // until all ticks are done
let log = sessions.log(&repository, "learner")?.ok_or(Error::Missing)?;
for one in &relearned.misplaced {                              // tick, occurrence and reason
    let supplied = log.supplied(one.tick, one.node, one.supply)?;
    // The number of the entry and the value, as the codec wrote it. Look at it, and keep it.
}
let without = relearned.misplaced.iter().map(|one| (one.tick, one.node, one.supply));
let corrected = sessions.begin_corrected(&repository, "learner", without, operations(), &mut store, options)?;
let mut corrected = corrected.ok_or(Error::Missing)?;          // `left_out` says what it was not told
sessions.save_evolution(&mut repository, "learner, corrected", &mut corrected.evolution)?;
```

- **The first evolution stays as it is,** with every entry of its log. Nothing begins a corrected one by itself.
- **Nothing is left out that you did not name.** If something else has no place, or if you name something that has one or was never supplied, the call is refused as `Uncorrected::Misnamed`. It lists all of it at once. Leaving something out strands nothing else, since what has no place is heard by nobody.
- **No place means that the occurrence is not there.** If the right graph declares it differently than the wrong one did, its evidence is kept and goes to it, as with `learn_again`. So look at what an occurrence of that name is now.
- **Supplied means observations and replacements.** An observation that was withdrawn is listed too, and its withdrawal goes with it. A replacement that was taken back is not.
- **It learns every tick anew,** on the commit that the first one last started from, and takes no saved result and no checkpoint. Its graphs are those of an evolution that never had that evidence. Each tick and each correction has the budget of the options. If one is refused, or if you stop the call, nothing remains of it, and the next call begins from the start. Only what was saved of the first one counts.
- **If the file does not say any more what was found to be wrong,** the call is refused as `Failed::Refuted`, as `begin_evolution` is.
- **The first save writes everything at once.** So a small `Sessions::with_most_written` refuses it as `Error::Limit`. Nothing is written then, and the evolution can be saved with a larger limit.
- **An edit can be refused that a later correction would have prevented,** since the corrections of a tick follow after it, as when you make them yourself. Then no corrected evolution begins.
- **`Sessions::origin` says where it comes from:** the first evolution, its last entry then, and what was left out. An optional row keeps that. The first save also makes a branch `knotrail/corrected/…` at the base, with the first entry of both logs in its name. v0.9.0 leaves both alone. `Repository::recover` takes the row over if it can still be read. If it is lost, the branch still names the first evolution, and `left_out` is `None`, which does not mean that nothing was. **So keep `left_out` yourself.** If a branch of that name exists already, the first save is refused as `Error::Stale` and writes nothing.
- **If another result is found to be wrong before its first save,** it is saved and doubtful, and learns again like any other. After v0.9.0 has saved it, that holds too.

**If the base itself is wrong, this does not help,** since it learns on the same one. Begin a new evolution with `Evolution::new` on a commit that is right, and tell it the observations and corrections from `Log::entries`. Nothing in the file then says where it comes from.

### One session saved into two copies

**With v0.9.0, one running session that was saved into two copies of a file could leave one of them wrong.** This version does not do that. **Two copies that are both saved by v0.9.0 still can,** so move every process that writes to either. It took all of this together:

- The session computed on demand (`Evaluation::OnDemand`), and something was not computed yet at a save.
- The file was copied, and then the session was saved equally often in the original and in the copy, with no new entry in its log.
- The running session, which was saved in the original, was then saved into the copy. That save said that it was done, and the copy lacks what was computed before the last save in the original.

Whoever opens the copy and observes the next tick can get a value that was computed from an old one. `knotrail audit` and `Repository::check_sessions` find nothing. **If that may have happened to a file:**

- **Close the running session first.** In v0.10.1 and before, its next save can write the wrong rows back while it is open.
- **A `Session`:** call `Sessions::forget_results` for the file and open the session again. If it has a checkpoint, verify that too, as [these steps](#if-you-do-not-trust-the-saved-results) say. It computes from its evidence.
- **An `Evolution`:** take [all of these steps](#if-you-do-not-trust-the-saved-results). If it has learned since, its graph can be wrong, and that stays. A checkpoint from before says nothing about it, so a new one has to be made and verified.

This was reproduced with copies made on purpose. A session that computes everything at once, or was settled before each save, was right.

### Graphs that come from a wrong result

After a receipt found a wrong result, an evolution that may have learned from one is doubtful and says so itself. **Another session can run on a graph that such an evolution learned.** Nobody knows that it computed anything wrong, so it is refused nothing. It is told: `Session::base_trust` says what is known of the graph that it was given, for an evolution through `Evolution::session`.

| `BaseTrust` | Meaning |
|---|---|
| `Wrong` | An evolution learned this graph, or one in its history, and learned another in its place after the refutation. Learning again on the same base does not help. Name another one, with `rebase` or `begin_again` |
| `Affected` | An evolution learned it and is still in doubt, or gave it up before it learned again. That is a possibility and not a finding |
| `NoKnownIssue` | Nothing was found to be wrong, or nothing that this is known to rest on |
| `NotKnown` | Nobody can say, and `Unsure` says why: nobody has looked, there was more to look at than the limit allows, something is damaged or could not be read, or the graph can be one that an evolution gave up before a save |

`Wrong` and `Affected` name the base, the commit that was learned, the evolution that learned it, and every session with a refutation. Which of these results the graph comes from is not recorded.

- **This only reports.** No graph is repaired, given up or written anew, and a session that is warned goes on and is saved as before.
- **When it looks:** at opening, at a `rebase`, when a session without learning is revised, when learning again completes, and in `Sessions::begin_evolution` and `Sessions::begin_corrected`. **A session that was begun and not opened cannot ask by itself,** also after it was saved, and neither can one in a repository in memory. They never say that there is no known issue while they cannot know of refutations, but that nobody has looked. `Sessions::base_trust` looks when you call it, and `Repository::check_bases` and `knotrail audit` do so for every saved session.
- **It is as old as the look.** Only `NoKnownIssue` is compared with the refutations of now. That an evolution has learned again since is not noticed before the next look.
- **Several corrections between two saves hinder no answer about the base.** A save leaves out the graphs that a later correction replaced before it. The log names only the last commit of each. A session on the base itself does not rest on them. One on that last commit is warned, if it has it from elsewhere. For a graph that builds on the same base and is explained by nothing else, the answer is `Unsure::GivenUp`, unless the evolution learned it since it is trusted again. That also happens to a graph that somebody committed on the base by hand, or that another evolution learned there.
- **The look has a limit,** at opening 10,000 commits of history, as many of what was replaced, and 250,000 entries of logs. It does not count as work of a call. If the limit ends it, the answer is `NotKnown`, or a warning that was found by then. After a refutation, about 1,000 learned commits with ten rebases or corrections far back are enough to reach it. `Sessions::base_trust` and `Repository::check_bases` take a larger one.
- **Once a result was found to be wrong, each look reads the logs of all evolutions again.** It took 2.6 ms with 4 sessions of 500 entries, and 33 ms and 12 MB more memory with 10,500 entries. From that, a look that reaches its limit at opening takes about 0.25 s, which was not measured. **A session without learning that moves to another commit at every tick pays that every time.**
- **While no result was found to be wrong, it reads nothing more.** Measured in processor instructions on small sessions, against the same version without all of this, in two series of two runs each: opening took between 0.2% less and 0.6% more, a rebase between 0.2% less and 1.0% more, a revision between 1.0% less and 0.6% more. A build in which only the look at opening was left out took 0.6 to 0.8% more to open too, so this is the spread of the measurement.

**What it does not find:**

- **A graph that somebody built anew by hand from doubted values.** It has no commit in its history that says so, and the answer is `NoKnownIssue`.
- What v0.9.0 replaced when it learned again is not confirmed to be wrong. It is `Affected` as long as the log names it.
- A commit that a doubtful evolution learned is `Affected` also if another one learned the same and is not in doubt.

### Graphs that v0.10.0 learned wrongly under a limit

**In v0.10.0 an evolution could learn wrong graphs without a word.** Nothing is wrong unless all of this holds for it:

- `Options::held_ticks` was set, at some time while it was corrected.
- Its operations choose what they read, with `Operations::is_candidate` and `Operations::select`.
- An earlier tick was changed with `intervene`, `withdraw` or `reinstate`, further back than the ticks that were held. Those are `held_ticks`, or one more than the longest delay if that is more. In every case that we found the change went further back than that.

An editor proposes edits to the graph. The result of one could be let go before it was asked what it proposes, and it then counted as one that waits. So its edits are missing in the graphs of later ticks. The observations and corrections in the log are right, and so is what each operation gives for its inputs.

**Nothing says so by itself.** The wrong graphs were saved. Opening such an evolution and `knotrail audit` do not notice them. In v0.10.0 `Log::verify_evolution` with `held_ticks` makes the same mistake, so it could confirm a wrong checkpoint and find a right one to be wrong.

**To find out,** use this version, work on a copy of the file, and leave `held_ticks` at its default in all of these steps:

1. Open the evolution.
2. Verify every checkpoint again that still counts (`Standing::has_authority`), **the oldest first,** and also those that have a receipt. Then make a new one and verify that. An evolution without a checkpoint needs only the new one.
3. Admit each receipt and save. If one has a finding, stop there.

**A new checkpoint alone is not enough.** Verifying starts from the latest earlier one that counts. If that was confirmed wrongly, it starts from the wrong graphs and finds nothing. From the oldest on, each starts from one that was just looked at again.

If no receipt has a finding, the graphs are what the evidence leads to. **If one has, learn again** as described [above](#when-a-result-was-found-to-be-wrong), and save. [This test](../tests/foreign_held.rs) does all of it with three files that v0.10.0 wrote.

**Graphs that others took over stay as they are.** That goes for a branch that was published, and for an evolution that was begun or rebased on such a graph. Once the finding is saved, `Session::base_trust` [names them](#graphs-that-come-from-a-wrong-result) for the sessions in the same repository. Give those another base. The repository of somebody who took a graph elsewhere does not know of the finding, so tell them. After a merge, look at each of the evolutions that went into it.

### Commits that v0.9.0 left out

**v0.9.0 could leave commits out of a save and say that it was done.** It happened if an evolution was rebased on a commit that it had learned itself, and two or more commits up to that one were learned since the last save. The save wrote the new base and not what it builds on. This version writes all of it, or refuses the save as `Failed::Unpublished`.

**How to recognise such a file:**

- `Sessions::open_evolution` refuses the evolution as `Unopened::Lacking` with a commit that the file lacks. v0.9.0 often opened such a file all the same.
- If a call is refused as `Error::Incomplete` in a file that v0.9.0 wrote, run `Repository::check_sessions` and the rescue below. An evolution can open while something is missing further back in its history.
- `knotrail audit` and `Repository::check_sessions` say that a saved session is damaged. They name only the first one that they find. Only they notice what an evolution lacks that was rebased on a commit of another damaged one.
- `Repository::compact` is refused as `Failure::Graph(Error::Incomplete)` and drops nothing. In v0.9.0 the error is `Error::Missing`.

**`Repository::backup` copies the damage.** Check older backups too. An evolution that still runs in v0.9.0 is told nothing, so check the file.

**What the evolution was told is not lost.** It is in the log, and the same operations make the same commits from it again, under the same names:

```rust,ignore
let mut copy = repository.backup(&path)?;                      // work on a copy
let sessions = Sessions::of(&mut copy, codec, capacity)?;
let mut store = copy.load(Verify::Now)?;
let mut left = names.to_vec();                                 // every evolution in the file
while !left.is_empty() {
    let (mut again, mut refused) = (vec![], None);
    for name in &left {
        let log = sessions.log(&copy, name)?.ok_or(Error::Missing)?;
        let made = log.evolution(operations(), &codec, &mut store, options.clone(), Budget::UNLIMITED);
        if let Err(e) = made {
            again.push(*name);                                 // perhaps after another one
            refused = Some(e);
        }
    }
    if again.len() == left.len() {
        return Err(refused.unwrap().into());
    }
    left = again;
}
copy.compact(&store, &[], limit)?;                             // writes what was missing
Repository::check_sessions(&path)?;
```

- **It needs the operations that the evolution was saved with,** under the same version and methods. It can learn the whole history again, so nothing does it without being asked.
- **Follow every evolution in the file into the same store before you compact.** As long as commits of one are missing, the compaction is refused and changes nothing. If one was rebased on what another one had learned, following it can be refused as `Error::Incomplete` until the other one was followed. So the loop tries the refused ones again as long as one more succeeds. One whose operations are gone keeps the whole file from being compacted, and the others go on as before, as far as they open.
- **The budget is for the whole call,** for all rebases with a gap and for following the log behind them. It has to be enough for all of it: a second try with the same budget and a new store gets no further. The work grows with the number of rebases that have a gap, because each is followed by itself. In one measurement 1, 10 and 100 rounds of four ticks took 47, 1,432 and 69,277 operations, the last in 1.3 seconds, and 24, 211 and 921 once nothing was missing. 327 rounds of two ticks took 227,606 in 3.8 seconds.
- **In v0.9.0 the log has to be read again** with `Log::read` from its entries, because following it starts from the last checkpoint that counts. That works here too and gives the same.
- **Then open every evolution** and go on with the copy. Keep the old file until you have.

**If the operations of that time are gone,** nothing can make those commits again, and this version does not open the evolution. The log still has everything that it was told. Begin a new evolution under a new name, with the operations that you have and a commit that is there, call [`Sessions::begin_evolution`](#when-a-result-was-found-to-be-wrong) before its first tick, and tell it the observations and corrections from `Log::entries`. It learns its own graphs, which need not be those of the old one. v0.9.0 may still open the old one, to read its results.

**A `rebase` to the first commit is no cure.** After several rounds of learning and rebasing it learns other graphs than those that were saved.

The rescue is tested on a file that v0.9.0 wrote, with three damaged evolutions. One of them does not open there, and one has verified checkpoints. Of 400 random files that v0.9.0 wrote, 219 had such a gap. This version refused exactly those, and after the rescue each had the commits that its log names.

## Evidence

- Sixteen random histories of 40 steps mix graph edits, observations, replacements, refusals, evaluation modes, thread counts, released results, memory limits and restarts through a file. After each step the results equal a run from repacked storage and a separate evaluator that shares no engine code. Another 602 histories passed by hand.
- Sixteen random histories let operations add, rewire and retype occurrences, new editors included, while the past is changed, refused and resumed. Results, causes and learned commits equal a cold run, and a separate evaluator gives the same values and commits. Another 300 longer histories passed by hand.
- In all random histories below, uses depend on values, on history or on a mix of both. Whatever the mix, provenance equals the causes of a cold run in which every use depends on history.
- Forty random histories mix waiting operations, partial inputs, missing and barring relationships, withdrawals, edits, refusals and restarts. Statuses and what each operation waits for equal a separate evaluator, and causes equal a cold run. Another 2,000 longer histories passed by hand.
- Separate tests cover the four cases the [acceptance test](../roadmap.md#goal-4-acceptance-test) requires.
- Ten random histories save after every step and mix in refusals, corrections, released results, restarts and a stranger who tries to save under the same name. Opened anew after each save, the session has every value, cause and provenance and runs nothing. A changed, missing or moved entry of the log is refused. A lost or changed row of a tick is made again from the log.
- A process is killed 12 times while it saves after every tick. No saved tick is lost, nothing runs again after a restart, and causes equal a cold run. Power loss is [only simulated](ordered2.md#a-simulated-loss-of-power).
- 500 random sessions that skip provenance agree after every call with sessions that do not, all provenance included, through edits that turn uses around, refusals, corrections and results left in doubt.
- Eleven changes that wait, wake, learn and correct the past are stopped at every point where the engine asks, and refused at every smaller bound that can matter in both measures. No result, cause or graph changes, and the same change then gives the same results and logical figures.
- Deliberate faults in accounting, invalidation, reuse, eviction, release, resuming and damage checks each fail at least one test.

The acceptance sequence was also run by hand on a trained QLM model, with QLM's code as the operations. After every step a new process rebuilt all results from storage and compared each distribution with QLM's ordinary run. All matched bit for bit. Times are single runs on a busy machine and exclude loading.

QLM's binding requests are operations that wait: a request waits until the slots it names have values. By hand, 1,000 random sessions with 25,744 steps ran each step through QLM's own code and through a `Session`, with 1,563 restarts through a file. **Both agreed on what waits after every step.** Of 279,660 operations 11% ran, and 8,306 requests woke. Slot contents were equal directly in 98% of steps. The rest is a difference in policy: QLM never uses an observation again once a later one replaced it or its slot was cleared, even if that change is undone. A session recomputes from the evidence that counts now, so the earlier observation returns. With that rule added from QLM's own records, every slot agreed.

An operation can apply the rule itself: it reads its own result of one tick ago, which lists what had ended. In 400 random sessions with 10,448 steps on QLM of 26 December 2026, this gave QLM's slots at all but 34 steps in 5 sessions. In all 34, QLM had *retired* the observation instead of replacing it, and so kept it out after its holder was corrected. In the one session looked at closely, that came from an edit that pointed a word at what it already meant. Whether that is meant is for QLM to say.

**Base block**, with 351 read weights fixed in the graph:

| Step | Warm operations | Cold operations | Warm ms | Cold ms |
|---|---:|---:|---:|---:|
| Change one weight, output unchanged | 4 | 111 | 6.7 | 88.1 |
| Continue, and the output now differs | 55 | 166 | 44.4 | 130.6 |
| Change one of two identical reads | 6 | 166 | 10.8 | 121.4 |
| New token after a cancelled attempt | 53 | 219 | 44.7 | 176.8 |
| Return to the first revision | 4 | 219 | 7.7 | 159.6 |

**Whole model**, with learned routing, the 5-gram exact memory and the mixture. Until a connection was edited, results also had to equal QLM's own composed session:

| Step | Warm operations | Cold operations | Warm ms | Cold ms |
|---|---:|---:|---:|---:|
| Strengthen a blocked read, output unchanged | 6 | 264 | 8.6 | 110.6 |
| New token opens it: one token on demand | 36 | | 18.2 | |
| Then the rest, and the output now differs | 50 | 350 | 32.9 | 160.6 |
| Resume in a new process | 0 | | 58.3 | |
| Continue there | 131 | 481 | 58.0 | 251.6 |
| Replace a past token | 155 | 636 | 77.4 | 548.5 |
| Restore it | 0 | 481 | 6.7 | 245.2 |

This checkpoint was fitted to read every earlier token, so nothing would ever be blocked. The whole-model run therefore uses QLM's sparse rule, the four best positive scores, on the same trained weights. The memory's tables are an outside resource named by `version`. They are not in the graph, so learning new counts was not tested on this model.

## Not done yet

- A cycle without a delayed use is refused as a whole. A cycle with one can be followed until it [comes to rest](#loops-and-absent-things), one tick per step.
- An operation can wait only for what it declares: its own observation, uses and row. Something elsewhere in the graph has to be reached by a use, for example [through a register](#loops-and-absent-things).
- Alternatives with equal inputs run separately unless they share an occurrence, because the occurrence is part of the cause.
- Each step of a loop takes a tick, which is kept.
- One trained model has [learned through `Evolution`](performance.md#a-trained-model-that-learns-while-it-reads), on scales and a bonus of its own. Its trained weights did not change, and no consumer outside this repository has done it.
- A correction that changes a graph can derive every later graph again, one commit per tick, and holds the results it replaces until it succeeds. Nothing bounds that memory yet.
- A change examines everything downstream, even where [only the evidence can have changed](#values-and-evidence), unless the session [skips provenance](#stopping-where-values-stay-the-same).
- Provenance does not say why a learned graph has the uses it has. A wrong `dependence` is found only by `check`, once it has had an effect.
- With uses that depend on values, a result that stays the same over many ticks can still need a record per tick, because its history grows.
- Observations are never removed from the log. [`Options::held_evidence`](#limits-on-memory) only takes them out of memory. A resumed session looks at every tick before it settles.
- Replacements and withdrawals are saved in full each time, so a session with very many of them still saves slowly.
- A save over the byte limit goes through all results that hold, to decide what to drop.
- **Opening and saving a long session is slower than in v0.8.0 if saved results have no limit.** [Below](#what-long-sessions-cost) are the figures.
- Operations run one at a time from the engine's view. A consumer whose runtime executes a whole subgraph at once must declare it as one operation.
- A dependency the consumer forgets to declare is noticed only if `check` runs after it has changed a result.
- Budgets count neither saving a session nor the memory used while a call runs.
- A stop is noticed only when the engine asks. An operation that never asks runs to its end.
- A call refused while it learned can leave unreferenced commits in the store in memory. Nothing is published.

### Limits on memory

By default a session keeps everything, as in v0.9.0. A long run sets three limits:

| Limit | What it is for | What goes |
|---|---|---|
| `Options::held_ticks` | Results of the latest ticks, and as many as the longest delay reads back | `Status::Lost`. It is found by its cause or computed again when a call needs it |
| `Options::held_evidence` | Bytes of what was observed and saved | Read again from the log and compared with its digest. If that fails, the call is refused and nothing has changed |
| `Store::hold_at_most` | Bytes of graphs that the repository has | Read again from the repository |

- **No answer, cause or commit depends on them.** What is computed again counts as `Spent::restoring` and has a bound of its own, `Options::restoring`. The logical work of a call is the same, also after an opening, with [one exception](#learning-again-under-a-limit). If the file does not tell what a limit had dropped, for example because v0.9.0 saved it last or a table is damaged, a call can be charged for more, and for less only by [what the opening itself established](#checkpoints). So it can after `Sessions::forget_results`, and [after a refutation](dropped-ranges.md#after-a-refutation) if v0.9.0 drops saved results of this one, or a save that has other results for the same causes. `Session::owes` says so. The same holds for an edit after which a use depends on history, if the session [stops early](#stopping-where-values-stay-the-same) and something was released, or was in doubt when it was opened.
- **A call that is refused can be told something else.** If several reasons apply while results are in doubt, a session with a limit can name another one of them, and what it reports as spent until then can differ, since it goes over the ticks in another order. Whether a call is refused is the same.
- **With `Store::hold_at_most`, save every running session before a compaction,** also before one by another process. It can drop the graphs of a correction that is not saved, since nothing in the file names them. Then the next call of that session is refused as `Error::Incomplete`. Nothing saved is lost, and a save cures it.
- **Memory still grows with the ticks.** With all limits set, a session of 10,000 ticks held 128 to 165 bytes for each after it was opened, about 250 with the windows of segments. At the peak while it opened it was about 220 for each, and windows of up to 129 kB for each segment on top. A shorter one needs more for each tick: from 500 to 2,000 ticks the peak grew by 469 to 578. With a checkpoint every 100 ticks it was about 340 at the peak, without the windows. It is the commit, number and digest of each entry, room in lists, and what is known of the operations that propose edits. After 100,000 ticks an opened session held 8.7 and 10.5 MB without learning and 21 MB with a commit at every tick, windows included and what SQLite takes left out, and 13 to 33 MB at the peak while it opened. Corrections and the heads of checkpoints stay as well. So the memory of a session is not bounded, only what takes most of it. This is to be reduced later, when a consumer needs it.
- **A tight `Store::hold_at_most` makes a long history slow to open.** One eighth of it is for the directories that say where objects lie, with at least 129 kB for each segment. If a directory is much longer than its part, nearly every object that is looked for reads the file again. A session of 100,000 ticks that learned at each had 384,000 objects in packs, whose directories take 18 MB. With a limit of 4 MB, opening read 30.6 GB, and 1.1 GB with none.
- **None of them bounds the joining of segments.** Every sixteenth segment of a level [joins the others](performance.md#publishing-small-commits), and their directories are in memory while it does. In a run of 100,000 ticks that learned at each, that gave short peaks of up to 105 MB for the whole process, about every 25,000 ticks. A segment of more than 16 MiB is not joined again, which bounds it, but with small objects it can be more than that. v0.9.0 does the same.
- **No call holds the results of the whole history.** A correction far back, a probe, a demand and settling go over the ticks with one window of results, and read the graphs of these ticks in passing. What still grows is the note of each result that the call reaches, which it needs to take all of it back. With one such result at each tick, and a graph for each, a correction of tick 1 took 53 bytes for each tick more, and a probe 130. The `Trace` that a call returns names them too.
- **One case is slow: an operation that [chooses its inputs](#dependencies-chosen-while-running) from far back, by their value.** With `Evaluation::OnDemand` nobody knows beforehand which old result it will choose. If that was never computed, or if the session cannot tell because it was opened again, the call goes back for it, and that can happen again for the next one. The answer and the logical charge stay the same. The operations that ran, in random graphs of 12 occurrences, as median and most:

  | First demand after so many ticks | Without a limit | With `held_ticks` |
  |---|---:|---:|
  | 20 | 84 and 157 | 321 and 1,133 |
  | 30 | 128 and 260 | 1,007 and 6,538 |
  | 40 | 208 and 301 | 2,407 and 19,119 |
  | 60 | 257 and 523 | 7,026 and 65,496 |

  This grows faster than the square of the history. It does not concern operations whose inputs are fixed by the graph: a demand after a correction of tick 1 and an opening ran 2,826 and 3,572 operations at 300 ticks, against 2,326 and 3,535 without a limit. **What helps: a larger `held_ticks`, or a demand for one tick after the other from the oldest on.**
- **Two more bounds belong to them.** `Options::restoring` says how much one call may compute again of what was let go, and has no limit unless you set one. The limit in bytes of `Sessions` says how many results stay in the file. What is in neither place has to be computed again.
- **Opening keeps to them.** It reads the log entry by entry and one checkpoint after another, and results outside `held_ticks` are not read. A damaged one among those is noticed when it is looked for, and then computed again. `knotrail audit` finds it at any time.
- **They save memory and not work.** Opening still reads the whole log and all rows. A tick can take more instructions with limits than without, and a correction of a tick that is no longer held costs its restoring.
- **A correction further back than `held_ticks` can cost as much as computing the whole history again.** What the affected operations read was let go, so it is computed again, and so is what that needs. If something goes on from its own value of the tick before, like a running total, the way back ends at tick 0. How far back the correction is then makes no difference. In a run that learns at every tick, where a total reads 90 terms of 720 observed cells, with `held_ticks` of 50:

  | A correction that changes the total at every later tick | `held_ticks` of 50 | No limit on results |
  |---|---:|---:|
  | 300 of 600 ticks back, millions of instructions | 36,729 | 228 |
  | 599 of 600 | 36,875 | 491 |
  | 1,000 of 2,000 | 137,564 | |
  | 1,999 of 2,000 | 138,552 | |
  | In memory at rest after 600 ticks, MB | 11.9 | 55.3 |
  | At most during the correction, after 600 and 2,000 ticks, MB | 33 and 36 | 55 after 600 |

  About 811 operations for each tick ran again there, and the correction of 1,999 ticks took 36 s on a shared M3 Max. All of it counts as `Spent::restoring`. A correction within the held ticks took 9 million instructions.
- **What helps against that.** Set `held_ticks` further than you usually correct: a correction within it restores nothing. Make several corrections together: with `Evaluation::OnDemand` each only marks what it affects, and one demand after them restores once. In a test of 300 ticks three corrections restored 57,087 operations one by one, and 18,907 together. **A checkpoint near by does not help.** The same correction restored the same number with a verified checkpoint every 50 ticks and with none, also after an opening. Reading lost results from what was saved is not built yet.

**What the work of a call should depend on is what the change affects,** and not the age of the session, the number of other sessions or the size of the graph. That is the permanent goal. Opening does not reach it yet, since it reads the whole log of the session, and so does the first save after it.

### Learning again under a limit

**A limit on held ticks can change what `Evolution::learn_again` is charged.** This departs from the rule that no limit changes the logical work of a call. It is so if all of these are true:

- `Options::held_ticks` is set, and the evolution has more ticks than that.
- A budget for logical work ends the call in the middle of a tick.

Then results that the call has established and paid for in that tick stay, and the next call does not pay for them again. Without the limit they are thrown away and paid for a second time. So a session with a limit can get further in a call, and can go on where one without it is refused as `Refusal::NoProgress`. In our tests it was never behind after any call and never refused more often. The sum of all calls was mostly lower, and in a few cases a little higher, since the calls end at other places. The graphs and values are the same, and if no budget ends a call, so is the charge of each.

### What long sessions cost

**Set a limit in bytes on saved results when the history is long.** Without one, this is a regression against v0.8.0. Opening reads every saved result with its value, where an `Archive` of v0.8.0 read a value only when something asked for it. A save writes a row for each occurrence whose provenance is new, also when its value stays the same.

| | v0.8.0, no limit | v0.9.0, no limit | v0.9.0, limit of 1.5 MB |
|---|---:|---:|---:|
| Open and run the first tick, millions of instructions | 434 to 438 | 27,538 to 27,564 | 308 to 310 |
| Elapsed | about 0.5 s | 7 to 14 s | about 0.07 s |
| Peak heap, MB | 2.8 | 446 | 5.1 |
| First save of the whole history | 0.11 s | 184 s (43 to 341) | 0.37 s |
| Each later save, of one more tick | 10 ms | 158 ms | 37 ms |

The first three rows are 2,000 occurrences and 2,000 ticks, and nothing reads an earlier tick. The last two are 1,000 running totals and 1,000 ticks, where each total reads its own value of the tick before. Values have 8 bytes. The M3 Max was shared, so the times are rough. More is under [performance](performance.md). A limit never changes an answer, but what it dropped is computed again when a correction needs it.

**Without a limit the files are larger too, and the first save after a restart reads more the longer the history is.**

**Set a limit before you correct a long history far back.** The save after a change at the middle writes the rows of all later results anew, and without a limit that can be many times what v0.8.0 wrote.

**The first save after opening also reads the whole log of its session,** and so does one after another process wrote. With entries of 82 bytes that is about 28 million instructions for 10,000 entries and 277 million for 100,000, or 5.6 and 44 ms. The [format](session-format.md) has the table, and says what the saves after it read.
