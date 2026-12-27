# Replacing part of a graph

**Experimental**, with the `compute` feature. Publishing also needs `sqlite`. The API and the stored bytes will change.

A smaller formula, a cheaper model or a program can take the place of part of a graph if whatever reads that part cannot tell the difference. Knotrail checks the shape of a replacement, shows both versions to a contract that you supply and keeps what the contract saw. **You decide what counts as the same.**

```sh
cargo run --locked -p knotrail --example substitute --all-features
```

The [example](../examples/substitute.rs) replaces two spreadsheet cells by one. A first attempt counts an amount once instead of twice. Tried only with an amount of zero it looks right, but one observation is not enough evidence, so nothing is published. With two more it is rejected. The next replacement forgets a discount, and nobody tries one, so it is accepted. When a discount turns up, the recorded trial is repeated with it and fails. The replacement is taken back, and a change made since then stays.

## The steps

| Step | Call | What it settles |
|---|---|---|
| Choose the region | `between`, `boundary` | Which occurrences may change, what they read and who reads them |
| Try a replacement | `trial` in memory, `substitute` on a branch | Whether it fits, and whether the contract accepts it, rejects it or cannot tell |
| Keep the receipt | Published with the commit | What was replaced, by which edits, on what evidence |
| Ask again | `requalify` | Whether the evidence is reproduced, or what a contract with more observations or higher demands concludes |
| Ask in a later commit | `requalify_at` | Whether the replacement still holds in the graph as it is today, with everything others changed since |
| Take it back | `ordered2::revert` | The earlier region returns and later work stays |
| Release what it used | `resources` | Whether any commit you keep still needs a file or a weight |

## What fits

A replacement can have any shape: fewer occurrences, more, or the same ones wired differently. It is judged by what it did to the graph and not by how its edits were written.

- Occurrences outside the region keep their declarations and rows, including the order of slots.
- A use that reads the region may read another occurrence or port of it instead. Its identity, slot, weight, role and properties stay.
- The replacement may read only what the region already read. If it needs more, include that in the region.

A replacement can close a cycle through the outside if the region already read something that depends on it. The shape does not show that, because delays are yours to define. `Panel` refuses such a graph when it runs it.

Anything else is a `Misfit` that names the occurrence or use. The trial also lists parts of the replacement that nothing outside depends on.

## Contracts

A `Contract` observes one version at a time and compares what it saw. `observe` gets a `Version`: the graph to look at, its part of the region, and the graph of the original, on which both versions run before the first tick of the candidate. Its span says from which tick the candidate runs and which ticks are judged. Its version must identify everything that decides, because a receipt is only comparable with evidence from the same contract.

It reaches one of these verdicts:

| `Verdict` | Means | `substitute` |
|---|---|---|
| `Accepted` | The candidate may replace the original | Publishes the commit and the receipt |
| `Within { terms, furthest }` | The same, within [a tolerance](#a-tolerance) that you name | Publishes the commit and the receipt |
| `Preferred { objective, original, candidate }` | **Not the same.** Your own [objective](#a-preference) prefers the candidate | Publishes the commit and the receipt |
| `Rejected` | The evidence speaks against it | Writes nothing |
| `Insufficient(text)` | The evidence decides neither way | Writes nothing |

The text says what is missing, in your words. It is text so that a stored receipt explains itself without your code. Knotrail keeps it and never reads it. A program that has to act on the reason can work it out from the evidence, as `Panel::gap` does. There is no yes-or-no shortcut, because either answer would be wrong for insufficient evidence.

`Panel` is a ready-made contract. It runs both versions on the same observations with your operations and compares results after every tick. If the replacement will be [taken up later](#taken-up-at-a-later-tick), set `from` to that tick. An operation that refuses ends the trial without a verdict. Name further occurrences in `watched`, for example results in the region that nothing reads.

| `Scope` | Runs | Compares | Use it when |
|---|---|---|---|
| `Graph` (default) | Every operation | Every result outside the region, and what is read from the region | You are not sure |
| `Readers` | What readers of the region need | What is read from the region | Operations depend only on the values and ports they read |

With `Readers`, an operation that audits how its input came about can notice a replacement that was accepted, and a spare part of the replacement that nothing reads is never run.

One difference rejects, however little else was seen. Agreement is only enough if there was something to see. `needed` says in how many ticks each use of the region, and each watched occurrence, must have had a value.

- **Results outside the region do not count.** They are compared, but many of them cannot notice a replacement.
- **Waiting at the same time does not count.** It is agreement that nothing has arrived, and says nothing about the value that will. If one version waits and the other does not, that is a difference. If a use is meant to wait forever, set `needed` to zero, and waiting together is enough.
- **With nothing to compare the evidence is insufficient, whatever is needed.** That is so without observations, or if nothing reads the region and nothing is watched. It used to be a refusal, which left no receipt to ask again with.
- **The same value twice counts twice.** Whether observations differ enough from each other is for you to judge, in your own contract.

**A panel covers its own observations and nothing else.** Two versions can agree on every number so far and differ after the next one, because an operation can read earlier ticks. Put the longest history you have into the panel, and requalify when something new turns up.

## A tolerance

`Panel` compares identities, so one bit is a difference. `Tolerant` wraps a panel and asks your function about every two values whose identities differ. Scope, watched occurrences and `needed` stay those of the panel.

```rust
Tolerant {
    panel,
    terms: Terms { name: "absolute difference up to 0.1".into(), version: 1 },
    agree: |a: &f64, b: &f64| {
        let difference = (a - b).abs();
        Agreement { is_within: difference <= 0.1, difference: Some(difference) }
    },
}
```

- **It never looks exact.** The best verdict is `Within`, even if nothing differed. It carries the name and version that you gave and the largest difference that you reported. The evidence names them too, whatever the verdict.
- **Knotrail does no arithmetic on values.** It only keeps the largest of the differences you report. If you report one that is not a number, the values do not agree, whatever else you say.
- **You answer for the name.** Change the version whenever the function changes. Knotrail cannot see that it did.
- **Some differences no terms allow:** a value on one side only, and another port.
- **Everything compared has to be within the terms.** With `Scope::Graph` that includes what later operations made of the difference. With `Scope::Readers` it does not.
- **Tolerances add up.** Two replacements can each be within the terms while both together are not. Each receipt is true and neither says so. To find out, try both as one replacement of the graph that has neither.

It holds a copy of every compared value of both versions for every tick while it runs. The receipt holds only their identities.

## A preference

A replacement can change behaviour on purpose, because an objective of yours prefers what comes out. Your contract then returns `Preferred`, with the name and version of the objective and the two scores that you gave. Knotrail keeps them as text and never compares or reads them.

- **It is no equivalence and never becomes one.** `requalify` and `requalify_at` report the verdict that your contract gives then, and a stored preference is not read as any other verdict.
- **`Panel` and `Tolerant` never return it.** They compare behaviour and know no objective.
- **You answer for the scores.** The receipt shows which scores were given, not that they were measured well.

## Taken up at a later tick

**What a trial accepts from one first tick can serve other values if it is taken up at another. `Panel::from` says at which tick to judge it. With zero, the replacement is there from the start.**

From then on the replacement reads its own past. At ticks before it was taken up it was not in the graph, so a delayed read of an occurrence that only the replacement has gives "before the start". Take a running sum that is moved to another ID, with 1 given at every tick:

| Tick | 0 | 1 | 2 | 3 | 4 | 5 |
|---|---:|---:|---:|---:|---:|---:|
| The original | 1 | 2 | 3 | 4 | 5 | 6 |
| The replacement, from the start | 1 | 2 | 3 | 4 | 5 | 6 |
| The replacement, taken up at tick 3 | 1 | 2 | 3 | **1** | **2** | **3** |

It stays wrong for as long as the sum runs. A panel with `from: 0` accepts, `requalify` reproduces the receipt, and `Evolution::check` finds no fault, because this is what the graphs give. [A test](../tests/late_start.rs) shows all of that. A panel with `from: 3` rejects.

**With `from`, both versions run on the original up to that tick.** There the candidate is taken up as an `Evolution` or `Session::revise_from` would do it: earlier ticks keep their results and it has none of its own there. Ticks from there on are compared, and only they count towards `needed`. If the history ends before, the verdict is `Insufficient`. [Tests](../tests/trial_from_tick.rs) compare what the panel sees with what an evolution serves, for every first tick of a short history.

**The direct readers of the region are compared too,** also with `Scope::Readers`. What the region gives can be the same at every compared tick, and a reader still be wrong. Take a part without any state that passes on what is given. It is moved to another ID at tick 3, and its reader gives what the part had a tick before:

| Tick | 2 | 3 | 4 |
|---|---:|---:|---:|
| Given, and so what the part gives in both versions | 12 | 13 | 14 |
| The reader, with the original | 11 | 12 | 13 |
| The reader, with the replacement taken up at tick 3 | 11 | **nothing** | 13 |

At tick 3 the reader asks for tick 2, when the new part was not there. That tick is not among those compared, so only the reader shows it. So a replacement that changes a reader on purpose in a way that you allow needs a contract of your own. With `from: 0` this scope compares only the uses, since every tick that a use can read is compared.

**A receipt says which history was judged.** `Receipt::span` holds the tick from which the replacement ran and the ticks that were compared. For `Panel` that is `from` and the rest of the history. The engine keeps what a contract says there and does not check it, so for a contract of your own it is your word. `requalify` and `requalify_at` refuse a contract for another first tick as `Refusal::OtherStart`, before anything runs. **An evolution does not look at receipts,** so nothing stops it from taking up a replacement at a tick that no receipt is about.

**What to do:** judge a replacement on the history that it will really have.

- **Publish and run anew.** A new session or evolution on the new commit computes every tick with it, which is what the panel judged. So does `Session::revise`, because a session has one graph for all ticks.
- **If a session is to take it up later,** judge it from its next tick on and use [`Session::take_up`](#taking-it-up-with-its-receipt).
- **If an evolution is to take it up later,** set `from` to the first tick that will run on it, and give the panel the real history up to there. The verdict is about that tick and that history. Another first tick needs another trial.
- **Keep the IDs of what has a past.** An occurrence that stays in the graph under its ID keeps its earlier results. That is no proof: what it reads can still be new.

**What it took.** `Trial::original.effort` and `Trial::candidate.effort` count the operations that were examined, that ran, and whose result was found instead, over the compared ticks. An operation that nothing touched is not examined. The numbers depend on what was remembered. They are not in the receipt, and no verdict of `Panel` or `Tolerant` uses them. A contract of your own counts by adding each trace to `Version::effort`.

**Judge enough ticks after the first one.** What a delayed use lacks shows only once something reads it. Judged at one tick, a wrong replacement with a delay of two is accepted, and differs soon after. Judge at least as many ticks as the longest delay plus one. Where delayed uses follow one another, down to the reader, add their delays first. **Nothing checks this:** the verdict rests on the evidence, and that does not hold the delays. **For a running total no number of ticks is enough.** It can agree for as long as you look and differ at the next tick.

An accepted trial never says that two computations are the same. It says that they agreed on what was judged.

### Taking it up with its receipt

`Session::take_up(&mut store, &receipt)` lets the ticks to come run on a replacement, if the receipt is about exactly that. It is refused as `NotTaken`, before anything changes:

| `NotTaken` | The receipt |
|---|---|
| `Verdict` | has a verdict that `substitute` does not publish either |
| `Undeclared` | does not say what it was judged with, as all from before v0.9 |
| `OtherOperations`, `OtherNumerics` | was judged with another `Operations::version` or `numerics` than the session has |
| `OtherCommit` | starts from another commit than the session follows |
| `OtherStart` | is about another first tick than the next one |
| `OtherPast` | knows only the original, and an earlier tick of the session ran on another commit |

The identity of the receipt goes into [the log](compute.md#the-log) as the reason of the move, and a session that is made again from the log moves again. `Session::revise_from` still moves without evidence, and writes the reason that you give it, or none. Making a session again does not look for the receipt, so keep it if somebody is to read why.

**A contract says what it ran with** in `Contract::rules`, and the receipt keeps it. `Panel` and `Tolerant` do. By default a contract says nothing, and then a session does not take its replacements up. A codec is not among the rules, because a trial writes no values. The log refuses another codec by itself.

**What it does not check:**

- **Whether the session was told what the panel was told.** The version of the contract covers the observations, but only as one digest with everything else. Give the panel the real history.
- **Later corrections.** Whoever corrects an earlier tick changes the history that was judged.
- **A second replacement in one session** is refused as `OtherPast`, because a panel runs everything before the first tick on one commit. It would have to be told which commit each earlier tick ran on.

**An `Evolution` cannot do this yet.** It finds each graph from the one before it and what its editors propose, and nothing else. Correct an earlier tick, or make it again from the log, and every later graph is found anew, without a replacement that came from outside. It would need:

1. **A new kind of entry in the log,** with the tick, the edits and the identity of the receipt. The commit is not enough, because a learned edit before it leads to another one. This is a change of the [session format](session-format.md).
2. **The replacements by tick in its state,** applied each time that the graph of that tick is found, in a fixed order with what the editors propose there.
3. **A rule for a graph that is no longer the original.** After a correction the evidence is about another commit. The choices are to refuse the correction, to drop the replacement, or to keep it and say so. Asking again needs the contract, which the engine does not have.
4. **Trials on a past with several commits.** An evolution that has learned anything ran its earlier ticks on others, so today every receipt would be `OtherPast`.

Until then an editor can propose the replacement, as in [the tests](../tests/trial_from_tick.rs). Nothing looks at a receipt there.

## Publishing

`substitute` publishes the commit and its receipt in one transaction. Anything that is not accepted writes nothing, and `Receipt::keep` stores the receipt of such a trial if you want it. One with insufficient evidence can be asked again with `requalify` when there is more. No lock is held while the contract observes. If the branch moves meanwhile, the proposal is refused.

A receipt holds the edits, so the candidate of any trial can be built again and gets the same identity. Backups and compaction keep receipts.

New receipts are written in format 4, which ends with a digest that shows damage. The digest does not show who wrote it. A version before v0.9 refuses them, and then lists none of the receipts in that repository.

Receipts in formats 1, 2 and 3 are still read. Commits, region, edits, contract and verdict mean what they meant, and one in format 2 or 3 is written again byte for byte, so its checks are still found. **One thing can no longer be told.** [Causes](causes.md) are built by other rules since v0.9. The engine puts none into a receipt, but a value can hold one if an operation reads the history of its input, and so can the evidence of your own contract. So `Receipt::causes` says under which rules the evidence was made. If `requalify` finds other evidence than an older receipt has, `is_reproduced` is `None` and not `false`.

They name no first tick, and count as from the start.

A check is written in format 2, which also names the span. Format 1 is still read.

What counts is in the evidence in full: each use of the region and each watched occurrence, for every tick. Of the other results that `Scope::Graph` compares there is one digest for each tick. It shows that one of them differs and not which. To see which, run the trial again. Up to v0.7.7 all of them were listed. `Panel` has another version since, so requalifying an old receipt with it is a new judgement and not a reproduction.

## After later edits

`requalify` starts from the original commit again and knows nothing of what others did since. `requalify_at` asks about a commit you name, such as the head. It compares that commit with **the same commit with the replacement taken back**, which is what `revert` would give. Both have every later edit, so what differs is due to the replacement.

It runs your contract anew. Nothing of the old evidence counts, and uses that were added later count like the others.

The answer holds a `Check`: which receipt it is about, by digest, the commit it was checked at, the commit it was compared with, the evidence and the verdict. `Check::keep` stores it and `checks` lists those of a receipt. It says nothing about any other commit, so ask again after the next edit. Nothing is published or taken back by itself.

| Later edit | Result |
|---|---|
| Changes what the region reads | Compared, on the new inputs |
| Reads the region in a new place | Compared there too. Without a value there, the evidence is insufficient |
| Reads something that only the replacement has | `Displaced::Read` names the use. Without the replacement there is nothing to compare it with |
| Changes a part that the replacement left alone, also inside the region | Compared |
| Changes a part of the replacement, takes back half of it or replaces it again | `Displaced::Changed` names the parts. Ask the receipt of the newer replacement, or try a new one |
| Removes what only the original needed | `Displaced::Changed`, because the original cannot come back |
| Takes the replacement back | `Displaced::Gone` |

As in a merge, a row is one part. If the replacement pointed a reader at another occurrence, any later change to the row of that reader counts as a change of the replacement. A commit that does not come after the replacement gives `Displaced::Never`. None of these is a verdict.

A second replacement elsewhere is one more later edit. Each can then be asked in the presence of the other.

## A new input needs a new observation

A later edit can add an input that your panel does not observe. If the operation gives a value without an observation, the panel sees one and may accept, though the input never varied. **Add observations for whatever was added before you ask.**

## Taking it back

`revert` applies the opposite of one commit to the current head. Directly after the commit it restores the exact earlier state. After later changes it keeps them, and names a conflict if one touched the same occurrence or row or needs what would go. History only grows. The new commit is a valid graph and not yet a qualified computation, as after any [merge](ordered2.md#edits-branches-and-merges).

## Releasing resources

Being accepted, being published and being safe to delete are three different things. `resources` lists every resource that the commits you name refer to, on occurrences and on uses. Name all heads, all commits you may go back to and all open readers. What is missing from that list can be released. A commit that cannot be read is an error, never an empty answer.

Knotrail deletes nothing by itself.

## Evidence

- 4,000 random proposals are judged as an independent reading of both graphs judges them.
- One occurrence replaces two and two replace one, and three generations of the graph give the same results.
- A delayed difference passes a short panel, fails a longer one and is taken back without losing later work.
- A branch that moves during a trial wins, and neither the commit nor the receipt is there.
- On the graph of a trained QLM model with 28 positions, 36 operations were merged into 18, and every result outside them stayed the same to the bit over 5 ticks. The merged operations still use the model's weights.
- On the same graph, each of 315 learned reads was removed on its own. **308 removals passed a panel of 2 ticks, and 87 of those failed one of 5 ticks.** One of the 87 was published, reproduced after reopening, rejected with the longer panel and taken back to the exact original state. This took one prompt and one later observation, so it says nothing about how many reads the model needs.
- 1,296 small trials, with inputs that arrive or not in every combination, end as a plain recursive evaluation says under each of three demands. So does the panel's verdict on every pair of behaviours of up to two points and two ticks.
- Evidence that is too short becomes enough with another tick, and one more observation then refutes the replacement.
- Receipts written by v0.6.1 keep their verdict, and their evidence is reproduced byte for byte.
- A receipt is refused when cut anywhere, when extended, with any single bit changed or with an unknown verdict. In format 1 a changed bit in the evidence shows only through the repository, which hashes every note.
- 2,000 random series of later edits, on one right, one wrong and one restructured replacement: whenever there is an answer, the commit it was compared with is the original graph with those edits, and the verdict is that of running both graphs from nothing.
- A wrong replacement that agreed on every observation is rejected after an edit of something else, on the same observations, while `requalify` still reproduces its receipt. Another is found only by an input that did no harm before the edit.
- **TinyStories-1M with its trained weights, 1,089 operations at 16 positions, run by [a program](../qualify/larql/examples/substitution/main.rs) with LARQL's operations.** The 32 operations of the feed-forward block of layer 4 were replaced by 16:

  | Replacement | Verdict on 4 prompts | After a later edit of the graph |
  |---|---|---|
  | The same arithmetic in one operation | Accepted, bit for bit | Accepted |
  | Weights in 16 bits | Rejected bit for bit. Within 0.1 for every number of every row, the furthest apart by 0.00202 | Within, by 0.00202 |
  | Half of the hidden units | Rejected, also within 0.1. The furthest apart by 15.19 | Not published |
  | A table of the inputs it met | Accepted, and wrong | Rejected |

  The 16-bit block was published under its terms, checked again after an edit that also read the block in a new place, and taken back to exactly the commit it had been compared with. Layers 0 and 7 gave the same verdicts.
- There the evidence of a receipt for 4 ticks takes 6,272 bytes, where it took 394,928.
- Receipts written by v0.7.7 are read and written again byte for byte.
- A preference is published, reproduced and found again in a later commit as a preference. With any single bit of its stored form changed and the digest made to fit, no other verdict is read.
- An independent review attacked the first version with 25 tests. Its findings are fixed or described above, and the tests for them are part of the suite.

## Not shown

- That a replacement holds on anything but the observations that were run. The trials on TinyStories used 4 prompts that differ in one token.
- That the 16-bit block is good enough for any use of the model, or faster. It is smaller in bytes and computes in 32 bits.
- How far several replacements within a tolerance are from the original together.
- An independent review of `requalify_at` and `Tolerant`.

## Not done yet

- No program that is not itself made of the model's weights has taken the place of a neural part and held. The table above did not.
- Each call loads and verifies the whole repository.
- A check runs both versions wholly, however small the later edit was.
- A check of a replacement whose reader's row was changed later has to be made as a new trial.
- Dependencies that a consumer keeps in its own code are invisible here.
- Panels start from an empty history. They do not continue a live session.
- In the CLI and Workbench you can [try another plan](cli.md#try-a-plan-first) on the history of a live graph. That keeps no receipt.
