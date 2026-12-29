# Change one connection and keep the earlier graph

Use `cargo build --locked -p knotrail-cli` from the repository root. In a fresh scratch directory the following POSIX shell walkthrough uses Python only to take the commit out of what the CLI prints.

```sh
tool=$PWD/target/debug/knotrail
work=$(mktemp -d)
cd "$work"
commit() { python3 -c 'import json,sys; print(json.load(sys.stdin)["commit"])'; }
base=$("$tool" demo grid.db | commit)
query='MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
"$tool" query grid.db main 4 "$query"
"$tool" repoint grid.db main 1 1 5 main
"$tool" query grid.db main 4 "$query"
"$tool" diff grid.db "$base" main
"$tool" query grid.db "$base" 4 "$query"
"$tool" repoint grid.db "$base" 1 0 5 trial
"$tool" audit grid.db 3
"$tool" view grid.db main edited.html
```

Generator 1 has three uses. Repointing zero-based slot 1 changes the ordered result from 4, 4, 5 to 4, 5, 5. The other two slots keep their targets. The change is a new commit on the branch `main`, and the first commit is its parent and still answers as before. The second change continues the first commit, where `main` no longer is, so it begins a branch `trial`. Now the repository has three commits.

## Commands

**The [format](ordered2.md) of the files is experimental,** and the commands can change before 1.0. All of these work on a repository: one that `demo` or the library made, one that [`knotrail-convert`](#files-of-earlier-versions) made, or the `graph.db` of a live graph.

| Command | Result |
|---|---|
| `demo NEW_REPOSITORY` | Create a repository with a grid of 12 occurrences and 16 uses on the branch `main` |
| `inspect REPOSITORY [COMMIT]` | Every branch with its last commit, and how many objects and bytes are stored. Or one commit |
| `verify REPOSITORY COMMIT` | Build the graph of one commit again from its rows and compare the two. It takes all 64 digits of a commit that you kept. A branch or fewer digits are refused, since whatever they lead to would hold |
| `query REPOSITORY COMMIT VISITS PATTERN` | Run one [bounded pattern](query-planning.md) |
| `view REPOSITORY COMMIT OUTPUT.html` | Write a page that shows the graph and needs nothing else |
| `repoint REPOSITORY COMMIT SOURCE SLOT TARGET BRANCH` | Give one use another target and publish that as a commit on BRANCH |
| `log REPOSITORY COMMIT [MOST]` | The commit and those before it, with parents and sizes, each after all that continue it. It lists 100 unless told otherwise, and `revisions` counts all |
| `show REPOSITORY COMMIT ID` | One occurrence: its declaration, what it `reads` in slot order and what it is `read_by` |
| `diff REPOSITORY COMMIT COMMIT` | Occurrences and uses that the two declare differently, before and after |
| `reach REPOSITORY COMMIT ID` | All that an occurrence depends on and all that depends on it, the nearest first |
| `why REPOSITORY COMMIT ID INPUT` | The shortest way by which the first depends on the second |
| `audit REPOSITORY [COMMIT] STEPS` | Rebuild every graph and replay every change, up to a commit or for all branches. Refuses if there are more commits than STEPS |

**COMMIT** is the name of a branch, or a commit by at least its first four hexadecimal digits, in either case. Whatever could mean two commits is refused.

**BRANCH** has to end at COMMIT, so nobody's later change is passed over. If there is no such branch, it begins there. That is also how you continue from an earlier commit. A change that would change nothing is refused. A branch cannot be removed.

**A new branch and its first commit are two writes.** If the second one fails, because the disk is full, somebody holds the lock or the repository is damaged, the command fails and the new branch is there, at COMMIT. No commit is lost, and no other branch moves. The same command goes on from there once the cause is gone. On a branch that is there already, `repoint` is one write, which happens or does not.

**Only `demo`, `repoint`, `forget-results` and `live` write,** and `view` writes its page. No other command creates or changes a file, not even the files that SQLite puts beside a database. Another process may have the repository open and publish meanwhile. If that spoils a read, the command reads again, and gives up if the file keeps changing.

**A repository left by a stopped process** can usually be read as it is. If its log has no index, or if there is a journal to undo, only a writer can put that in order. The command then says so at once. Copy the file with its log and packs first, since what repairs it also writes to it, whether it is damaged or not. Then open it with `Repository::open` in the library. A file of an older version, or of another program, is never opened for writing: it is refused by name, and no file beside it changes.

**Everything is read into memory and checked first,** packs included. A repository larger than memory needs the library, which can [map its packs](ordered2.md#repository-packs-and-recovery).

- A query takes at most 100,000 visits and reads at most 10,000,000 uses. The page shows 1 to 512 occurrences and at most 4,096 uses. It holds all their data, so keep it as private as the repository. There is no network service. The visual overview may group parallel connections. Inspect the slots for their separate identities.
- IDs, origins, weights and numbers in properties are decimal strings, because JavaScript would round them. A property names its `type`: `bool`, `int`, `uint`, `float`, `text`, `bytes` or `resource`. Bytes and pins are hexadecimal.
- `reach` and `why` follow every use. The repository does not know which ones an application delays.

## What a commit proves

**A commit is not the digest of a file.** Two repositories with the same commits can differ in every byte, so do not compare files, and `sha256sum` cannot check a commit. A commit names the state of the graph, the change that led to it and its parents, each by its digest. Two equal graphs with different histories have different commits and the same `state`.

- `audit` builds every graph again, replays every change and compares both with the commits. If the repository was [recovered](ordered2-format.md#a-recovered-repository), `recovered` says from what. That is no damage. `verify` does the first of these for one commit.
- [`scripts/ordered2_reader.py`](../scripts/ordered2_reader.py) is a second reader in Python that shares no code with the engine and was written from the [description of the bytes](ordered2-format.md) alone.

Both also compare the lists of branches, notes and saved sessions with [what there has to be](ordered2-format.md#the-seal), so a changed or lost name is refused.

**`audit` also checks every saved session:** that its log is whole, that what it keeps for each tick is what the log says, that every commit it names is there with its history, and that checkpoints and saved results are those that were saved. If something does not hold, the command exits with 1 and names the first such session. Results that were left out or forgotten are no damage. It runs no operation, so it cannot tell whether one would give the same result again. The library has the same check as `Repository::check_sessions`.

**If a result was found to be wrong, `audit` says what that means for the graphs that sessions were given.** `bases` lists every saved session with one of four answers in `base`: `confirmed wrong`, `potentially affected`, `no known issue` or `not known`. The first two come with the `commit` that the session was given, the one that was `learned` wrongly, the session that it was `learned_by` and the sessions that were `refuted`, each with the number of its receipts. The last one says `why`. This is no damage, and the command succeeds. STEPS is also the limit of this look, and if it is reached, the answer is `not known`. While no result was found to be wrong, `bases` is not there. The library has it as `Repository::check_bases`. See [what it finds and what not](compute.md#graphs-that-come-from-a-wrong-result).

**`results` is there only if the file has saved results that nobody vouches for.** Something was found to be wrong, and then an older version wrote results. This is no damage, and the command succeeds, but **no session can be saved into that file until these results are dropped.** The sentence is the one that a refused save gives, and says what to do. The library has it as `Repository::has_suspect_results`. See [what it means](compute.md#when-a-save-is-refused-because-of-suspect-results).

**`forget-results REPOSITORY` drops all saved results,** for all sessions. By itself it changes nothing: it says what would be dropped and what to type then, which is the same with `--i-have-a-copy`. Observations, logs, graphs and checkpoints stay, and results are computed again. Those of an operation that is gone are lost, so copy the file and its packs first. A program that has the file open can go on and save afterwards. This mends no graph that was learned from a wrong result: [take all the steps](compute.md#if-you-do-not-trust-the-saved-results).

**After a checkpoint is damaged or lost, the audit of that file does not pass again.** The message names the session and the entry of the first one. `Repository::recover` and `backup` keep the row as it is, so neither cures it.

- **What still works:** the session opens without that checkpoint, goes on and is saved. No answer changes, and opening may compute more. The branches, the logs, the ticks and the commits were checked before the audit stopped, and SQLite still checks the whole file.
- **What was not checked:** the saved results, and whether other checkpoints are damaged too. `compute::tables::audit` checks the results of one session. `Sessions::forget_results` drops those of all, and they are computed again. What an evolution learned from a wrong one stays, so [take all the steps](compute.md#if-you-do-not-trust-the-saved-results).
- **What to do:** take the last good backup if nothing that you need came after it. Otherwise open the session again and make a new checkpoint, so that later ones do not rest on the damaged one. The audit goes on naming the old one.

**`audit` also lets SQLite check the whole file,** whatever came of the rest: every page, the list of free pages and every index. A damaged page need not show in any commit, and still make the next write destroy something. If SQLite finds anything, the command exits with 1, repeats up to five of its messages and says what to do:

1. Write nothing more to the file, and copy it with its log and packs before anything else. Opening it with `Repository::open` writes too.
2. Take the last good backup. `Repository::backup` refuses the damaged file, unless the damage is only in saved results or in an index. One that v0.9.0 made of it is none: it has the same wrong rows or lacks some, and SQLite may not find that there any more.
3. Without one, `Repository::recover` makes a new repository if only the order of rows, an index or saved results are wrong. `row … missing from index` is such damage. The row is still there, and in the new repository its index is made again. It refuses if a page of an index or of saved results cannot be read at all, since it copies the whole file first.
4. Otherwise save [what can still be read](ordered2-format.md#if-one-of-these-tables-is-damaged), branch by branch, from a copy that is opened with `Repository::open` and loaded with `Verify::OnRead`. `Repository::look` reads everything at once. That leaves out sessions, commits that no branch reaches and every branch that does not pass.

The library has the same check as `Repository::check_file`. It says nothing about what the rows mean, and does not look into packs. The rest of `audit` does that.

### What an audit costs

The check of SQLite reads the whole file. Measured on an M3 Max with other work, on a disk in memory:

| Database | The check |
|---|---|
| 9 MB | 5 to 11 ms |
| 105 MB | 72 to 225 ms |
| 1.05 GB | 0.65 to 2.3 s |

**A file that is not in the cache of the system was not measured** and takes at least as long as reading it. The rest of `audit` replays the whole history, and that was not measured here. With saved sessions it reads the history a second time, and all saved results once for each session.

Neither says who published a history. Keep the commit in a trusted place and name it by all 64 digits. A branch only says where the file ends.

## Files of earlier versions

The commands above do not read ordered1, the snapshots (`.ktr`) and journals of version 0.8 and before. A snapshot is recognised by its first bytes, and the command names `knotrail-convert`, which turns it into a repository. A journal looks like any other SQLite database. So the command says that the file is a SQLite database of something else and not a repository, and that the converter is for it if it is an ordered1 journal. The converter is not on crates.io and not part of the workspace. Build it with `cargo build --locked --manifest-path convert/Cargo.toml`:

```text
knotrail-convert workbench/Fixtures/supply.ktr supply.db
knotrail-convert changes.journal changes.db
knotrail-convert changes.journal earlier.db ROOT
```

Each revision becomes a commit on `main`, up to the head of the journal or to ROOT. The converter reads the old file with knotrail 0.8.0, the version that wrote it. That version makes each commit and turns it back into a snapshot, and the converter stops unless the bytes are the same. The engine of this tree then makes the commit again, and the converter stops unless it is the same commit. A snapshot that names one before it becomes a first commit without parents, because that one is not in the file. The report then has its root as `parent_left_out`. The report lists the commit for each root, and the repository keeps the same list as [notes](ordered2.md#carry-a-history-over). The one number that each node had is its property `value`. See [what is carried over](ordered2.md#carry-a-history-over).

**A repository that v0.4 to v0.8 wrote is converted by the same call,** `knotrail-convert old.db new.db`. The new one has the same branches and notes, and every commit that a branch reaches, with the same pins. Its history is in one pack beside it. All of the history is in memory at once.

**The old files are only read, and no other program may write to them meanwhile.** A database is first copied beside the new repository, with its log, so there must be room for that.

- **A link leads to the file and its log.** Before v0.7.8 a pack was named after a link if the repository was opened through one, so name the link that was used. If a pack is missing, the message says so.
- **A file with several names (hard links) is refused.** Its log lies beside only one of them, and the file does not say which. Open and close it once with the old release under the name that was always used, copy it with its packs, and convert the copy.
- **A file that a stopped process left in the middle of a write is refused,** if its log has no index or there is a journal to undo. Open it once with the release that wrote it, which repairs it.
- **A file can hold a journal and a repository.** v0.4 to v0.7.8 allowed that. Convert each into a repository of its own, with `--journal` or `--repository` before the name of the file. Without that such a file is refused.

- **A note whose kind begins with `knotrail.` is refused by that name, and by how many notes have it.** These kinds belong to the engine since v0.9. Nothing is written then.
- **Old files have no sum over their branches and notes.** A name of a branch that had changed or was lost before the conversion looks like any other, so compare the branches in the report with what you expect.

**What stays only in the old file is in the report.** Keep the old file as long as you need any of it.

| In the report | What it lists |
|---|---|
| `commits_left_in_old_file` | How many commits no branch reaches, for example after somebody removed a branch from the tables. To convert them too, first give them a branch with `Repository::branch_at` of v0.8.0 |
| `sessions_left_in_old_file` | The names of saved sessions |
| `tables_left_in_old_file` | Tables and views that Knotrail did not make |
| `part_left_in_old_file` | `journal` or `repository`, if the file holds both |

**Saved sessions are not converted.** v0.8.0 reads those of v0.4.2 and later. Those of v0.4.0 and v0.4.1 need v0.7.7. A session in a file of its own is refused by name, by the command line and by the library. The file stays as it is.

**Whatever has the new name is complete, and any reader can open it.** What is made of a repository is read back and compared before it gets that name. A stopped conversion can leave these beside it, where NEW is the name that you gave:

| Left over | What it is |
|---|---|
| `NEW.reading-` and a number | A directory with a copy of the old database |
| `NEW.partial-` and a number, also with `-wal`, `-shm` or `-journal` behind it | An unfinished repository made of a journal or snapshot |
| `NEW.`, 16 hexadecimal digits and a name that ends in `.partial` | An unfinished repository or pack |
| `NEW.`, 16 hexadecimal digits, a dot, 64 more and `.pack` | A pack |

The first three can always be deleted once no conversion is running. **A pack can hold the history of a finished repository, so delete none while there is a file NEW.** The conversion was finished then, or made again. A pack of an earlier attempt looks the same and does no harm. `Repository::packs` names the one that is needed. Only if there is no file NEW, and there never was a repository of that name, are its packs left over too.

| Before | Now |
|---|---|
| `query FILE VISITS PATTERN`, `view FILE OUTPUT.html` | The same with a commit or branch after the file |
| `repoint FILE ROOT SOURCE SLOT TARGET NEW_FILE` and `publish` | `repoint` publishes on a branch |
| `restore DATABASE ROOT NEW_FILE` | Name the earlier commit in any command, or continue from it on a branch of its own |
| `migrate DATABASE HEAD NEW_REPOSITORY` | `knotrail-convert DATABASE NEW_REPOSITORY HEAD` |

## Run a graph that waits and changes

**Available, and can change with a minor release.** The directory format will change, so do not keep anything in it that must survive an upgrade.

The demo is a small shop. A payment needs an order total and two of three approvals. A buyer watches deliveries and connects a backup supplier when one falls short. Continue in the scratch directory from above:

```sh
"$tool" live demo shop
"$tool" live observe shop ada=1 delivery=10 backup=4
"$tool" live observe shop price=2.5
"$tool" live observe shop grace=1
"$tool" live withdraw shop 2 grace
"$tool" live observe shop edsger=1
"$tool" live observe shop delivery=3
"$tool" live observe shop
"$tool" live correct shop 4 delivery 12
```

| Step | Look at | Why |
|---|---|---|
| Ada approves | `payment` waits for `price`, `grace` and `edsger` | It lists where the waiting starts, not only its own inputs |
| The price arrives | `total` is 30 | It waited for nothing else |
| Grace approves | `approval` and `payment` complete | One arrival wakes the whole chain |
| Grace withdraws | `payment` waits again | Her approval stays on record. `reinstate` makes it count again |
| Edsger approves | `payment` is 30 again | Same amount, different reason |
| A delivery of 3 | `stock` is 3, `buyer` is 1 | The buyer reacts. Edits apply from the next tick |
| Nothing new | `stock` is 7 and reads `backup` too | The graph has a connection that nobody typed in |
| The report was wrong | `stock` is 12 and reads only `delivery` | The buyer never had a reason to act |

Every command is a new process. It takes a lock, resumes, makes one change, saves and prints the last tick. If it refuses, nothing changes. If another command holds the lock for more than five seconds, it gives up.

| Command | Result |
|---|---|
| `live demo DIR` | Create the shop in a new directory |
| `live start DIR PLAN.json` | Create your own graph |
| `live try DIR PLAN.json` | Run another plan on the same observations, report what would change and save nothing |
| `live revise DIR PLAN.json` | Follow another plan from the first tick on |
| `live check DIR` | Compare every result with a run from nothing. What differs is listed under `mismatches`. `compared` and `not_compared` count the results, and nothing is known about the latter. The exit code is 0 either way |
| `live observe DIR [NAME=VALUE ...]` | Run one tick. Inputs without a value keep their last one |
| `live status DIR [TICK]` | Show any tick on the graph it ran on |
| `live reach DIR NAME` | List all that an operation depends on and all that depends on it |
| `live why DIR NAME INPUT` | Show the shortest way by which an operation depends on another |
| `live correct DIR TICK NAME VALUE` | Replace a result at one tick. Use `original` as the value to undo it |
| `live withdraw DIR TICK NAME` | Let an observation stop counting |
| `live reinstate DIR TICK NAME` | Let it count again |

Put `--most N` first, as in `live --most 20 observe DIR price=3`, to refuse a change that would take more than N operations, everything it wakes included. `spent` in the output shows what a change took. `logical` counts the same whatever was cached, and `physical` counts what ran. See [budgets](compute.md#what-a-call-may-spend).

An input keeps the last value it was told. `correct` and `withdraw` at one tick therefore also reach later ticks, up to the next observation of that input.

### Ask what depends on what

`live why shop payment grace` says that `payment` reads `approval` in slot 1, and `approval` reads `grace` in slot 1. If there is no way, `is_dependent` is false and `path` is null.

`live reach shop grace` lists under `needed_by` what a change of `grace` can affect, the nearest first, and under `depends_on` what `grace` itself rests on.

Both look at the graph as it is now, with every connection that it has made so far. An operation that made a connection is not listed for that, because the graph holds the connection and not its reason. Neither command changes anything.

### Change the computation and not the answer

A bill needs a total. An audit records how that total came about. Run this from the repository root, where the two plans are:

```bash
knotrail live start sales cli/plans/audit.json
knotrail live observe sales left=3 right=4
knotrail live try sales cli/plans/audit-swapped.json
knotrail live revise sales cli/plans/audit-swapped.json
knotrail live revise sales cli/plans/audit.json
```

| Step | Look at | Why |
|---|---|---|
| Two numbers | `total` is 7, `bill` is 70 | `audit` is a fingerprint of everything behind the total |
| The swap is tried | `replaced` lists `total` without a difference, `noticed` lists only `audit` | Nothing is saved. The bill would stay 70 |
| The operands swap | `ran` lists the total and the audit. `bill` is under `kept_with_new_provenance` | The total is still 7, and the way to it is new |
| They swap back | `ran` is empty, and the audit and the commit are the first ones again | Every result was seen before |

`revise` works everything out again from the same observations on another plan. A plan that lacks an observed input, or gives the ID of an input to something else, is refused, and nothing on disk changes. A correction made with `correct` stays with the ID of its operation as long as the new plan has that operation. A plan that lacks an operation that was corrected or withdrawn is refused as well, until that is taken back.

### Try a plan first

`try` runs a plan on every tick so far and compares each operation that both plans have, to the last bit.

| Field | Meaning |
|---|---|
| `is_noticed` | Whether anything that the new plan leaves alone gave another result. Null before the first tick, because there is nothing to compare |
| `noticed` | Those operations, with the first tick at which they differ. A value of null means that it waits |
| `replaced` | Operations that the plan declares differently or lacks, with their own first difference |
| `new` | Operations that only the new plan has |

If nothing is noticed, the new plan did as well as the old one **on this history**. An observation that nobody has made yet can still tell them apart. To keep the evidence with a change, use [substitution](substitution.md) in Rust.

### Write a plan

A plan lists operations with an ID, a unique name, what they do and what they read. The [shop](../cli/plans/shop.json) is one. A weight defaults to 1.

| `does` | Result |
|---|---|
| `"input"` | The last value observed. Waits until there is one |
| `"sum"`, `"product"` | Combines each value times its weight |
| `"fingerprint"` | A number that stands for the whole history of what it reads. It changes when that does, even if the values stay the same, and so at every tick on which an input remembers its last value |
| `{"at_least": {"needed": 2}}` | 1 once enough of what it reads is not zero, 0 once that is impossible. Waits in between |
| `"none"` | 1 as long as nothing it reads is known to be other than zero, else 0. What has no value yet does not count, so this rests on absence and never waits |
| `{"connect": {"below": 10, "from": 9, "to": 10}}` | The first time its weighted sum is below the bound, makes a sum or product read one more operation. Reports 0 before, 1 at that tick and 2 afterwards |

A plan holds up to 4,096 operations. One that could ever read itself in a circle is refused, connections included, and the refusal lists the IDs of one such circle in the order in which they read each other. Values must be finite.

These calculations belong to the CLI. To run your own code, implement [`Operations`](compute.md) in Rust. A command resumes the whole history first, so its cost grows with the number of ticks.

## Output and failures

Use `knotrail --help` for syntax and `knotrail --version` for the build version. The binary name is `knotrail` and the Cargo package name is `knotrail-cli`. See [installation](getting-started.md).

Results are one line of JSON on stdout, and every output has `format`, which is 1. New fields can come without a new number. Errors are sentences on stderr with exit code 1, and stdout is empty then.

| Operation | JSON fields on success |
|---|---|
| Inspect or verify a commit, view | `commit`, `parents`, `state`, `occurrences`, `uses` |
| Demo, repoint | The same and `branch` |
| Inspect a repository | `profile`, `packs`, `objects`, `bytes`, `branches` with `name` and the fields of a commit |
| Query | `commit`, `query`, `visits`, `reads`, `result` (IDs, occurrences with `properties`, or a numeric count) |
| Log | `commit`, `revisions`, `log` with the fields of a commit |
| Show | `commit`, `id`, `label`, `origin`, `properties`, `reads`, `read_by` |
| Diff | `from`, `to`, and `nodes` and `edges` with `id`, `before` and `after`. Null means that it is not there |
| Reach | `commit`, `id`, `label`, `depends_on`, `needed_by` |
| Why | `commit`, `id`, `label`, `on`, `is_dependent`, `path` |
| Audit | `commit` or the number of `branches`, `revisions` |
| Live status | `tick`, `ticks`, `commit`, `operations` with `reads` and either `value` or `waits_for` |
| Live change | Also `changed_tick`, `ran` and `graphs_derived` |

- If a query needs more visits, count the starting lookup and all inspected slots. Retry with a larger number or narrow the pattern.
- If a branch is not at the commit that you named, somebody published there. Look at `log` before you repeat the change.
- For an output file that exists, choose another name.
- A pattern outside the [query subset](query-planning.md) must be rewritten. The CLI accepts a single quoted argument.
