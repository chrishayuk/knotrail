# Changelog

## Unreleased

**v0.10.0: long runs in less memory, and no trust in what was learned from a wrong result.** A session can hold the results of some ticks only, read its evidence and graphs again from the repository, and open within the same limits. Changes in a growing graph and corrections of the recent past take fewer instructions. A computation that was found to be wrong is not forgotten by a restart.

**Memory is not completely bounded yet.** A session still holds 130 to 170 bytes for each tick after it was opened, and needs more than 300 while it opens, measured with 10,000 ticks. This is to come down in v0.10.1. [What the limits cover](docs/compute.md#limits-on-memory).

Files of v0.9.0 open, and v0.9.0 opens files of this version. Two tables are new and optional, and [what v0.9.0 does not know of them](docs/compute.md#limits-on-memory) costs computation. **Look for [commits that v0.9.0 left out](docs/compute.md#commits-that-v090-left-out)** if you ever rebased an evolution on a commit that it had learned itself.

### Added

- **Limits on memory:** `Options::held_ticks` for results, `Options::held_evidence` for what was observed, and `Store::hold_at_most` for graphs. By default nothing is limited. No answer, cause or commit depends on them, and neither does the logical work that a call is charged. What a call restores is counted apart, as `Spent::restoring`.
- **Opening keeps to the same limits.** The log is read once, one entry at a time, and one checkpoint after another. Results outside `held_ticks` are not read. [How](docs/bounded-opening.md).
- `Session::held_from` says from which tick on results stay, and what `Session::demand` was asked for can be read until the next call, however old it is.
- **`Session::settle` says how far it came.** If a limit ends it, `Session::settling` gives the tick, and the next call goes on there.
- `Evolution::trust` and `Evolution::learn_again`, for an evolution that learned from a wrong result. See below.
- `Graph::occurrence` returns `None` for one that the graph does not have, and an error if that cannot be told.

### Changed

- **Breaking: `Session::observed` can fail,** since what was observed can be read again from the repository. Each item is a `Result`.
- **Breaking: what an evolution learned is in doubt once a result was found to be wrong,** in it or in any session of the repository, and that is known after every restart. It can be read and saved, and every change is refused as `Refusal::Doubtful`. `Evolution::learn_again` learns all graphs again, in as many calls as the budget needs, and the next save completes it. The graphs from before keep a branch, `knotrail/replaced/…`. In v0.9.0 a restart forgot the doubt.
- **After a refutation a session gives up what was saved of its results, and a checkpoint counts only if it was made after that.** `Standing::is_doubted` says so. In v0.9.0 a session could take a wrong result back from a checkpoint of its own that had been verified with the same broken operation.
- **Breaking: a call that a limit is too small for is refused as `Refusal::NoProgress`,** with what the next step needs. Before, that was `Refusal::Budget` without a size, and calling again did not help.
- **Breaking: `Error::Incomplete` is new, and `Error::Missing` now only says that what was asked for is not there.** If a store lacks an object that a graph names, that says nothing about whether an occurrence exists. Before, it was said to be missing, and `merge`, `revert` and `requalify_at` could take it for a conflict or for a replacement that never was there. That happened for example with commits of a saved evolution that another process had corrected and compacted. In v0.9.0. The C interface calls it `incomplete`, and Python has `Incomplete`.
- **Breaking: `Error::Lost` is new.** `Session::blockers`, a panel of a substitution, the C interface, Python and `knotrail live` said `Missing` for a result that was let go or lost, although it can be computed again.
- **`Repository::recover` makes the table of refutations again from the logs** if SQLite finds anything wrong in it, and says so as `Recovered::doubt_again`. Until then such a repository can be opened, and every save is refused as `Failed::File`. It leaves out the table of what a limit dropped in the same way, as `Recovered::dropped_again`. Then nothing is known of those places, and a call pays for more and never for less.
- **Trying one change after another takes about half the instructions.** This is for `Session::probe` and `Evolution::probe`. A session now keeps what a trial read of the graph for the next one, up to about 16 MiB for each session. It also finds results by the first word of their cause, and looks up and copies less for each operation. On a board of 1,723 operations a trial went from 7.72 to 3.43 million instructions, and on a chain of 200 it takes about 38% fewer. A program outside this repository saw about the same as the board. Values, causes, provenance, traces, budgets and stored bytes are meant to stay the same, and what a trial reads is charged as before, also when it was kept. Nothing in the API changes. See [the figures](docs/performance.md#trying-one-change-after-another).
- **A tick on a graph that learns, and a correction of recent ticks, take fewer instructions.** What was read of the graph is kept from one commit to the next where the two are alike, and a change in the past is followed only where it reaches.

### Fixed

- **Fix a backup that lacked rows and was said to be done.** If a page of the original had lost count of its rows, SQLite copied the rest and said nothing, and nothing in the copy showed that entries, ticks, checkpoints or results were gone. `Repository::backup` now has SQLite check the whole original first. If anything but saved results may be damaged, it is refused as `Failure::File`, and nothing is written. To keep such a file, copy the file itself while nothing has it open. [What it costs](docs/ordered2.md#what-a-backup-costs). In v0.9.0.
- **Damage in saved results takes no backup away.** If SQLite cannot read a page of them, the copy has none, and sessions compute them again. Such a backup failed before. An index that is damaged beside a whole table is made again in the copy.
- **Fix a save that said it was done and left out commits.** An evolution that was rebased on a commit it had learned itself, and that no save had written yet, was saved without what that commit builds on. The file could be opened, but its check said that it was damaged, and it could not be compacted. A save now writes all of it, or is refused as `Failed::Unpublished`. In v0.9.0.
- **Files that v0.9.0 left without such commits can be mended.** `Sessions::open_evolution` refuses them as `Unopened::Lacking` and says how. In a copy, `Log::evolution` learns the commits again from the log, with the same names, and `Repository::compact` with the same store writes them. Nothing is mended without being asked. [How to recognise and rescue such a file](docs/compute.md#commits-that-v090-left-out).
- **Fix a session that opened with a result it never had.** If another one had saved a different result for the same cause, it took the place of the first, also for the session that had saved that one. This happens only if an operation gives two results for one cause. Now [neither is kept](docs/compute.md#saving-in-the-repository) and both sessions compute it again. In v0.9.0.
- **Fix a right evolution that could be refuted for good.** `Log::verify_evolution` compared graphs from before a `rebase` too. If one of them had been wrong, or had room for a correction that the right one has not, the receipt said that the checkpoint was wrong. An evolution is now followed from its last rebase, with all evidence from before. If some of that has no place on the graphs learned there, the receipt names it. In v0.9.0.
- **A learned graph that could not be read just then is no longer taken for lost.** Opening is refused as `Error::Unread`, and nothing is learned again. The same holds for the commits of a checkpoint. In v0.9.0.
- A session that was saved with something in doubt is charged for it after an opening also if a limit on held ticks had dropped results that were saved before. They counted as one with what was in doubt, and nobody was charged for either.

## [v0.9.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.9.0) — 2026-12-28

**Computation that persists, in one file with its graphs.** A session is saved in the repository of its graphs and nowhere else. It goes on in another process, from a verified checkpoint if there is one, and its past can be corrected. Damage is refused by name or costs time. `knotrail audit` checks every saved session and has SQLite check the whole file, and `Repository::recover` makes a new repository of one whose rows or indexes are out of order.

Code and files of v0.8 need changes. Repositories of v0.4 to v0.8, snapshots and journals can be [converted](docs/cli.md#files-of-earlier-versions), saved sessions cannot. **Set a limit in bytes on saved results if the history is long:** without one, [opening and saving are slower than in v0.8.0](docs/compute.md#what-long-sessions-cost). The API can change before 1.0, and the format on disk is experimental.

### Removed

- **Breaking: `compute::Archive` is gone,** and [`Sessions`](docs/compute.md#saving-in-the-repository) is the one way to save a session. A file of sessions that v0.4 to v0.8 wrote is refused by name and stays as it was, also with a log beside it that a stopped process left. v0.7.7 reads it, and v0.8 if v0.4.2 or later wrote it.
- **Breaking: a saved session or evolution keeps its name.** Saving it under a second one is refused as `Error::Stale`. `Archive` allowed it.
- **A saved result that found no room is not tried again by the session that runs.** Whoever opens the session next saves it, if there is room then. `Archive` tried again at a later save. This costs time and changes no answer.
- **A result that was replaced before the first save is not saved.** If the correction is taken back after opening, it runs again. v0.8.0 saved such results too. This costs time and changes no answer.
- **The order in which results were last used is no longer kept.** If there is not room for all, those that hold nowhere go first, then those whose last tick is earliest.
- **A save is as durable as its repository.** `Archive` always asked the device to empty its cache. With `Durability::System`, a loss of power on macOS can now undo a save that was acknowledged. If you come from `Archive`, open the repository with `Durability::Device`.
- **Breaking: ordered1 is gone from the engine.** Repositories are the one storage format. `knotrail-convert` turns the snapshots and journals of version 0.8 and before into repositories. Gone are the modules `snapshot` and `journal` with `Snapshot`, `Node`, `Edge`, `Use`, `Row`, `encode`, `Journal` and `journal::Failure`, then `Query::inspect`, `Projection` and `Report`, and `ordered2::import`, `ordered2::export` and `ordered2::Migration`. `Query::run` answers on a `Graph`, and `ordered2::load` builds a first commit from a complete graph.
- **A journal of v0.1.0 to v0.8.0 is not safe against a loss of power,** and no release repairs that. Its last publication could be undone although it had been acknowledged, and on macOS all of it could be damaged, not always with an error. Convert a journal that is still needed.
- **Breaking: the feature `snapshot` is gone.** `query` is now `ordered2` alone, and `sqlite` is files for `ordered2` and `compute`.
- **Breaking: the request `import` of the C interface and `Graph.import_snapshot` in Python are gone,** without a replacement.
- The examples `grid` and `evolve` are gone. `incremental` writes its supply view as a repository, and `scale` no longer compares with ordered1.

### Fixed

These were found by [simulating a loss of power](docs/ordered2.md#a-simulated-loss-of-power). No power was cut, and none of them was seen on a real device. **v0.8.0 has all of them.** Which older releases have each one was read from their source, and not tried.

- **Fix backups that a loss of power could leave without a pack.** The database could have its final name while the name of a pack was lost. Such a backup was refused when it was read, and so was making it again. The opposite was possible too: files of SQLite beside a backup that had lost its name, which also kept the next one from it. In v0.7.8 and v0.8.0. Up to v0.7.7 a backup had its name first and was [worse](#v078--2026-12-27).
- **Fix `Durability::System` losing more than the newest publications.** On macOS a loss of power after a checkpoint could take everything that was only in the log, also old commits, and leave a repository that looked empty, without an error. A checkpoint now asks the device to empty its cache. SQLite makes one after about a thousand pages of log and when the last connection closes. In v0.2.0 to v0.8.0.
- **Fix a compaction with `Durability::System` that could be undone after the old packs had been deleted.** Then the history was lost. `compact` now returns only after a full flush. In v0.2.0 to v0.8.0, on macOS.
- Fix new repositories that a loss of power could leave damaged while they were created. They are now created with a full flush at any durability. In v0.8.0. Older versions create them in another way.

Another defect was found by stopping a process at every call:

- **Fix a backup that a reader refused.** If the process was stopped just after the backup got its name, `look` refused it until somebody opened it once for writing, which a disk that cannot be written does not allow. Nothing was lost. v0.8.0 has this too, and v0.7.8 by its source. A file that `Repository::recover` makes is readable from then on too. See [#142](https://github.com/chrishayuk/knotrail/pull/142).

### Changed

- **Breaking: repositories have a new format.** One written by v0.4 to v0.8 is refused by name and stays as it was. `knotrail-convert OLD NEW` makes a new one of it, with the same branches and notes and every commit that a branch reaches. The report names [what stays in the old file](docs/cli.md#files-of-earlier-versions): saved sessions, commits that no branch reaches, and tables of others. A file that holds a journal and a repository is converted in two calls, with `--journal` and `--repository`. A file with several hard links, and one that a stopped process left unfinished, are refused with what to do. [Every table](docs/ordered2-format.md#repositories) is described. A repository now has a format, a lineage, a number of its own for each copy, a state, features with what they need, the length of every pack and the number of commits of every branch.
- **A write that does not find its row is refused.** With two rows of the branches exchanged on their page, SQLite can miss one that is there. `publish` then said that it had saved, and the branch had not moved. Every write to branches, notes, sessions, packs and sums now has to change exactly one row, or the whole transaction is given up. A list whose rows are out of order is refused as well.
- **Nothing is written to segments, parts or notes whose rows are out of order.** SQLite then gave a new row the number of an old one. Every commit still loaded, until a later publication joined sixteen segments and removed the wrong rows. The engine now gives the numbers itself, reads back what it added, removes exactly what it read, and refuses such a list as `Damage::Segments` before the first change. So is a join or a compaction if the parts are not exactly those of the listed segments. `backup` refuses all of these too. [`Repository::recover`](docs/ordered2-format.md#if-one-of-these-tables-is-damaged) makes a new repository with the rows in order, those of saved sessions too, reads its lists, objects and commits back and leaves the old one as it was. It makes damaged indexes again, leaves out all saved results, which are computed again, and is refused unless SQLite finds nothing wrong in the new file. Every saved session is compared with its log. The new one says in a note that it was recovered. `check_heads` and `knotrail audit` name the disorder. **`check_heads` now gives the texts of these notes** in place of `()`. Only development versions of v0.9 had this.
- **A failed call removes only packs that it has made itself.** If the row of a pack was lost, and somebody published or compacted the same content again, a refusal removed the file with the only copy. Only development versions of v0.9 had this, v0.8.0 did not. A converter also leaves alone what another one with the same process number is writing.
- **A changed or lost name of a branch, a note or a saved session is refused,** as `Failure::Damaged` with the list that it is in. In v0.8.0 one changed bit could rename a branch without an error, and a lost branch looked as if it had never been. The repository now has [the number and the sum of the rows](docs/ordered2-format.md#the-seal), in format 2. Files of format 1 were only written by development versions and are refused. Asking for one branch now reads the list of all of them, 8 ms with 10,000. `check_heads`, and with it `knotrail audit`, compares all three lists.
- **Breaking:** kinds of notes that begin with `knotrail.` belong to the engine and are refused as `Failure::Reserved`. `Repository::restore` refuses a branch that is named twice before it writes.
- **Loading no longer reads every small segment.** They are joined in levels of 16, and `load_mapped` and `Verify::OnRead` read an object when it is asked for. After 20,000 small commits `load_mapped` read 16 KB in place of 50.5 MB. That is opening alone, which costs the same after any number of commits. Opening, loading, reading one occurrence, preparing one commit and publishing it read 144 KB together after 200 commits and 811 KB after 20,000. Publishing the 20,000 commits wrote 1.38 times as many bytes as with v0.8.0.
- **Breaking: damage is `Error::Damaged` and no longer `Error::Stale`,** which now means only that something moved on. Whoever answered `Stale` by loading the head and trying again would do so for ever.
- **`knotrail audit` checks every saved session too, and lets SQLite check the whole file.** It names a session whose log, ticks, checkpoints or saved results are not those that were saved, and says what to do if a page is damaged. The library has that as `Repository::check_sessions` and `Repository::check_file`. See [what it costs](docs/cli.md#what-an-audit-costs).
- A refused `publish_packed` leaves no pack file.
- `Repository::restore` makes a repository of commits, branches and notes that a program has already, and reads all of it back before it gets its name. It does not open it, so whoever is stopped leaves either no repository or one that a reader can open.
- **Breaking:** `Repository::compact` takes further commits to keep. It drops nothing and names the session, as `Failure::Unnamed`, if it cannot read which commits a saved session needs.
- **A compaction has SQLite check the whole database first,** in the transaction that drops the rest. If anything is damaged, also only saved results, it is refused as the new `Failure::File`, writes nothing and leaves no new pack. Dropping rows of a damaged tree could give back pages of another one, so that damage grew. The check took 72 to 225 ms with 105 MB and 0.65 to 2.3 s with 1 GB in the database, and other writers wait meanwhile. Packs are not part of it. The index that a saved session opens with is kept, and if it cannot be read just then, the compaction is refused as `Error::Unread` and writes nothing.
- **A repository in which such damage was found takes no more writes** until it is opened again: saves, publications, branches, notes and compactions are refused by the same name. Reading, the audit and `backup` go on. After damage that `Sessions::forget_results` can repair it stays open for writes.
- **Breaking:** a write that was committed before something failed is `Failure::Committed`, and `Committed` in Python. Do not write it again. Until now it looked like a write that had changed nothing.
- A store that reads on use no longer finds what a compaction dropped. New: `Error::Unread`, `Error::Damaged`, `Repository::recognise`, `lineage`, `copy`, `commits` and `check_heads`, and `length` and `objects` of a `Pack`. Packs that versions before v0.8 named after a link are no longer looked for.
- **Every cause and provenance is another one.** Each begins with the version of [the rules](docs/causes.md), `knotrail.cause.2`. `compute::CAUSE_VERSION` is that version.
- **Breaking: `check` returns a `Checked`** in place of a list. It has the `mismatches`, and counts the results that were `compared` and those that were `not_compared` because the session does not have them now. An empty list looked like a clean session also if nothing had been compared. Ask `is_clean`. `live check` and `graph_check` show both numbers.
- **`Codec::version` is required.** It names how values are written. A saved result is not used under another codec, also if its bytes could be read. What a session was told is saved with the name of its codec, and opening it under another one is refused.
- **`Contract::observe` takes a `Version`** in place of a graph and a part, which breaks every contract of your own. It holds both, as `version.graph` and `version.part`, the graph of the original, and the effort that a contract may count.
- **`Panel` needs the new field `from`.** Write `from: 0` for what it did before.
- **`Contract::span` is required.** It says from which tick the candidate runs and which ticks are judged. Receipts and checks hold it, and `requalify` and `requalify_at` refuse a contract for another first tick as `Refusal::OtherStart`. **A replacement that `Panel` accepts can serve other values if an evolution takes it up later.** [What to do](docs/substitution.md#taken-up-at-a-later-tick) is described, and an evolution does not prevent it. Format 4 names that hazard and stops evidence for one first tick from being stretched to another. It does not find the wrong values. A trial from the tick at which the replacement is taken up does.
- **A span that cannot be is `Invalid`,** when a receipt or check is written and when it is read: judged ticks that run backwards, or a first tick after the last of them. Otherwise the engine keeps what a contract says and does not check it.
- **New receipts have format 4,** and `Receipt` has a new field, `causes`. Formats 1 to 3 are still read and keep their meaning. If such an older receipt has other evidence than a repeated trial, `is_reproduced` is now `None`, because other causes can be the reason. Versions before v0.9 cannot read format 4: once a repository holds one, they cannot list any of its receipts.
- **`Operations::method` is gone.** In its place `methods` gives a `Methods`, whose `of` answers what `method` did and whose `name` names all of them together. The name has to change whenever `of` answers differently for any occurrence. A saved session holds it, so that opening under another method uses no result where it held before, and asks about no occurrence. An evolution that would then have learned another commit at any tick is refused as `Unmade::OtherCommit`, which has the new field `tick`. Causes do not change. In Python and C nothing does. See [which method made a result](docs/compute.md#which-method-made-a-result). A save that would move a saved tick to another commit, without an entry that explains it, is refused as `Failed::Moved`.
- **`Operations::version` has to cover every other answer of the consumer,** also `dependence`, `select` and `identity`. The documentation named fewer.
- **`Operations::version` has to cover `delay`, `topics` and `watches`.** With an index they are compared before each run, and `Refusal::Redeclared` says that the operations changed and their version did not. Without an index nothing changes.
- `Options` has a new field, `index`. Code that lists every field needs it, or `..Options::DEFAULT`.
- **Resuming and a first tick on demand cost nothing for each occurrence.** Everything is in doubt without a list of it, and the graph is asked once a call goes through all. With an index, resuming, the first demand, tick and correction look at what they concern: the same uses, calls and entries in memory with 1,000 and 100,000 occurrences. The first tick on demand therefore counts no physical reads any more.
- **An evolution no longer derives a tick again because of a former editor.** An occurrence that was an editor only in a graph that no tick has any more still made ticks be visited after a correction. Results were right, but the logical work, and so whether a budget sufficed, depended on graphs of the past. The code of v0.8.0 does the same. That was read there and not run.
- **`pin` has the small feature `digest`,** in place of `snapshot`. `ordered2` brings it along, and `sqlite` enables `ordered2`. No stored byte changes.
- **The command line no longer reads ordered1.** It recognises an old snapshot by its first bytes and names `knotrail-convert`, a program of its own that turns snapshots and journals into repositories, keeps each old root as a note beside its commit, and is not on crates.io. It does not tell a journal from another SQLite database: it says that the file is a SQLite database of something else and not a repository, and that the converter is for it if it is an ordered1 journal. The converter is not in the workspace. Build it with `cargo build --locked --manifest-path convert/Cargo.toml`. It reads old files with knotrail 0.8.0, the version that wrote them, and refuses a conversion unless this engine makes the same commits. `publish`, `restore` and `migrate` are gone. Commands that change a graph publish it, an earlier state is opened by its commit or continued on a branch, and the converter does what `migrate` did. See [before and now](docs/cli.md#files-of-earlier-versions). With `publish` goes a small defect of v0.8.0: a refused `publish` could turn an empty file into an empty journal.
- **Workbench works on repositories.** It opens one at any of its branches, edits in memory and saves a copy with the new commits. If somebody published on that branch meanwhile, saving is refused, because the copy would not be what is shown. It names the converter when it is given a snapshot or a journal. Its queries, sizes and errors are those of the command line. `root` is `commit` there and in `knotrail live` too, so programs that read that output have to follow.
- **`demo`, `inspect`, `verify`, `query`, `view` and `repoint` work on repositories.** They take a commit or a branch, and queries give the results, order and visits of v0.8.0. `demo` makes a repository. `repoint` publishes on a branch, and refuses a change that changes nothing. `verify` takes all 64 digits of a commit, and neither a branch nor fewer digits. In the output `root` is `commit`, `parent` is the list `parents`, and the sizes are `occurrences`, `uses`, `objects` and `bytes`, also in `log`, where they were `nodes` and `edges`. A node has `properties` in place of its one `value`. `repoint` does not call a branch like a commit, or nothing. `profile` is only in what is said about a whole repository. **A commit is not the digest of a file,** so `sha256sum` no longer checks it. See [what does](docs/cli.md#what-a-commit-proves).
- **Every JSON output of the command line has `format`, now 1,** and its errors are sentences. A query says which bound refused it.
- **`cypher::parse` gives its own error `cypher::Refused`,** which tells a wrong syntax, a text that is too long, too many hops and too large a number apart. The last three were all `Error::Limit`.
- **`Error::Syntax` is gone.** Nothing but `cypher::parse` gave it. In Python `WrongSyntax` is gone too.
- **Less work for the cause of each operation.** The bytes of its uses were copied and encoded again to be hashed. Now they are hashed as they are stored. No cause and no stored byte changes. A consumer found it.

### Added

- **`compute::Sessions` saves a session in the repository of its graphs.** What it was told, the commits that an evolution learned, a branch that moves with it and the closing of results in doubt are one transaction. `open` and `open_evolution` go on with every result that was settled, in this process or another. Losing a result [costs time and changes no answer](docs/session-format.md#results-and-where-they-hold), a damaged one is not used and is counted, and a session that somebody else saved since is refused as `Error::Stale`. One limit in bytes covers all results and the rows that say where they hold. `look` tells the number of entries and the digest of the last one. Opening reads the whole log and all rows of the session for now. A version that does not know sessions can read such a repository and not write to it.
- **Damage in saved results costs time and blocks no save.** Rows out of order, lost or doubled ones and an index that does not fit change no answer. A save that meets them checks the whole file, drops the results of all sessions, puts the rows of ticks in order and saves in the same call. `Sessions::forget_results` does this on purpose. If anything else is damaged, such as a page that two tables name, both are refused as `Failed::File`, change nothing, and the way out is a backup from before the damage, or `Repository::recover` where it helps. `tables::save`, which works in a transaction of the caller, gives `Failed::Derived` where `Sessions::save` begins again by itself. A session is found without the index of names, so damage there does not hide it.
- **A save reads the whole log of its session before it commits,** and refuses one that nobody could open afterwards, as `Unread::Damaged`. It takes longer the longer the log is: about 28 million instructions with 10,000 small entries. [Save every so many ticks](docs/session-format.md#what-says-that-something-can-be-used) in a long run. Damage that comes later, or below pages that SQLite holds in memory, is not noticed.
- **`compute::Log`: what a session was told, in order.** Every accepted call of a `Session` or an `Evolution` is one entry, with the commit it led to, the logical limit it was accepted under and a digest over all entries before it. Refused calls and probes leave none. `Log::session` and `Log::evolution` make the same one again from it, up to any entry. If another commit comes out, that is refused with the entry and both commits. Another version of the operations, the codec or the numerical rules is refused by name before any value is decoded. **A session that is never saved keeps every value that it was told,** also a replacement that no longer holds, until `hand_over`. [How it works](docs/compute.md#the-log).
- **Checkpoints of a session.** `checkpoint` of a `Session` or an `Evolution` writes down the commits and the results that later ticks can read, and costs no replay. `Log::verify_session` and `Log::verify_evolution` compute them again, in any process and while the session goes on, and give a `Receipt`. After `admit` and a save, the session is made from there and not from the beginning. A change to an earlier tick makes a checkpoint void for good. A lost checkpoint costs time and nothing else, and `whole_checkpoint` makes one that needs no other. **Breaking: `Status::Lost`** says that a session made again from its log has not computed a result yet, and `blockers` refuses with `Error::Missing` where it meets one, or one that was released. [How it works](docs/compute.md#checkpoints), and what is missing.
- **A checkpoint that counts and is lost is reported.** `tables::audit` returns a `Serving`, and `Log::serving` gives the same after loading: which checkpoint a session goes on from, which ones that count have no whole row, and which build on those and are useless for going on. Before, the only sign was a slow opening.
- **Checkpoints in a repository.** `Sessions::save_checkpoint` and `save_evolution_checkpoint` keep one with the save that names it, and `Sessions::log` gives the log to verify it with. Opening takes what has no whole row from the checkpoints that count. If the row of a tick is lost, an evolution learns again only since the last of them. A receipt that found a difference drops every saved result, of all sessions, in the transaction that saves it.
- **A checkpoint names the [methods](docs/compute.md#which-method-made-a-result) that it was made under,** and so does its receipt. Under others nobody goes on from it, and verifying it is refused as `Unmade::OtherMethods`. `Log::serving` takes that name.
- **`Options::restoring` and `Spent::restoring`.** A session that was made again from its log restores what it lacks when a call needs it. That has a bound and a figure of its own, so a bound on logical work refuses the same calls as in a session that never stopped. `Options` has one more field.
- An evolution no longer visits a later tick only because an occurrence is in doubt there that was an editor in another graph. Such a visit changed nothing and counted the edits of that tick once more.
- **`compute::tables`** keeps the log in SQLite, with a row for the session, one for every tick and the checkpoints, inside a transaction of the caller. A save adds only new entries, and one with another codec or other operations than before is refused by name. `Sessions` uses it. [Every byte](docs/session-format.md) is described, with a fixture and a reader in Python.
- **`Session::revise_from`** moves to another commit from a tick on. Earlier ticks keep theirs. It takes the pin of a reason, which goes into the log.
- **Open a session without asking the consumer about every occurrence.** `DeclaredIndex` keeps who reads an earlier tick, who has a topic and who watches one, beside the graph and in the same kind of segment. Following an edit costs what was edited and gives the index that making it again gives. Name one in `Options::index`. See [the guide](docs/compute.md#opening-without-asking-the-consumer).
- `Options::needs_index` refuses to open without a usable index, and `Refusal::Unindexed` says why.
- `OrderIndex` keeps the heights that stopping early needs. Sessions do not read it yet.
- The bytes of graphs, commits and packs are the same. The two indexes add [an object kind and four maps](docs/ordered2-format.md#indexes) that no commit names.
- **Pattern queries on `ordered2` graphs.** `Query::run` takes a `Graph` and `Limits` and gives an `Answer` with the commit, the visits and what was `Found`, where nodes come with their properties. The plan, the Cypher subset, its limits, the order of the results and the visits are those of `Query::inspect` on ordered1 in v0.8.0. A small query costs more than it did on ordered1, and following uses backwards reads the whole rows of their owners, which the visits do not bound. So a second limit bounds the uses that are read and what is kept of them, and is refused as `Unanswered::Reads` with their number. See [visits and reads](docs/query-planning.md#visits-and-reads) and [the figures](docs/performance.md#a-pattern-query-on-both-formats).
- **`Operations::numerics`** names the numerical rules that all results are made under. It is part of every cause and of the version of a `Panel`. By default nothing is declared, and then `version` has to cover them.
- **`compute::ExecutionContract`** holds the version of the operations, that of the codec and the numerical rules, with bytes that can be stored. The log of a session stores it.
- **`Verdict::Preferred`** is for a replacement that behaves otherwise on purpose, because [the consumer's own objective](docs/substitution.md#a-preference) prefers it. It names the objective and both scores, is published, and never looks like an accepted one. `Panel` and `Tolerant` do not return it. A `match` on `Verdict` needs an arm for it.
- **`Panel::from` judges a replacement from the tick at which it is taken up.** Up to there both versions run on the original, and then the candidate is taken up as an evolution would do it. This finds the wrong values that a trial from the first tick cannot see. `Tolerant` works on top of it. An evolution still does not look at receipts, and nothing checks that [enough ticks were judged](docs/substitution.md#taken-up-at-a-later-tick).
- **A trial reports the work of both versions,** as `Side::effort`: operations examined, run and reused.

### Documents

- Propose the [storage of v0.9](docs/storage-0.9.md) for review, and record in the [roadmap](roadmap.md) that ordered1 goes before v1.0. No code changes.
- Settle 22 questions about checkpoints that an independent test asked of the [storage of v0.9](docs/storage-0.9.md): what makes one void, when a receipt counts, what a cut refuses, and how to go on after each.
- Say [what a consumer declares to be restored completely](docs/restorable.md).
- Bring the page on [where the goals stand](docs/acceptance.md) up to date with what the reviews of 27 December 2026 found.

## [v0.8.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.8.0) — 2026-12-27

**A smaller engine with one way to do each thing, and storage that was tested against failure.** Code for v0.7 needs changes. [The API of v0.8](docs/api-0.8.md) shows them side by side. Repositories, packs and sessions that v0.7.7 wrote continue without conversion, except packs of a repository that was opened through a `file:` URI.

Anyone who uses `ordered2::Repository` or `compute::Archive` should upgrade. Most of the faults in storage that are fixed below are in v0.7.7 too, and some of them could lose data. If you cannot change your code yet, [v0.7.8](#v078--2026-12-27) has the fixes for them on the old API.

### Removed

- **Sessions saved before v0.4.2 are no longer read.** They are refused as `Unsupported` and stay in the file. To move one, resume it with v0.7.7 and save it again. Files from v0.4.2 on continue as before, which files written by v0.4.2 and v0.7.7 now show in the tests.
- **Remove `watch`.** Nothing used `Watches` or `Ruled`: a trial on QLM gained nothing, and QLM keeps its own rule. In `compute`, [topics](docs/compute.md#conclusions-that-rest-on-absence) tell an operation when something absent appears. [v0.7.7](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#what-a-conclusion-rests-on) is the last version that has the module, with its tests and the `latest` example.
- **Remove `replay`.** Nothing used `Replay`. Correcting an earlier step without running all of them stays [a requirement on the roadmap](roadmap.md#the-needs-one-by-one), and comes back when a consumer needs it. [v0.7.7](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#correct-an-earlier-step) is the last version that has the module, with its tests and the `correction` example.
- **`incident`, `outgoing` and `holders` are private.** `linked` has `Incoming`, `Outgoing` and `Related` with all their methods, so only paths change: `knotrail::linked::Incoming` in place of `knotrail::incident::Incoming`. `Holders` is gone. [`Attributes`](docs/architecture.md#attributes-and-who-holds-a-value) or [`Postings`](docs/architecture.md#values-in-order-of-arrival) finds who holds a value.

### Fixed

- **Fix what an eager evolution computes after `release` and after resuming.** Its next change established every result at every tick again, so releasing gave no memory back for long, and the first tick after a restart cost the graph times all ticks. Now it computes what the change affects and what is in doubt at the new tick, as a session does. **So after `release` or a restart, an earlier result can be absent although you compute with each change.** Ask for it with `demand`, or for all with `settle`.
- **Fix packs that were damaged and reported as published.** `publish_packed` and `compact` wrote to a file named only after the process. Two open repositories on one database in one process could write into the same file, and both said that all went well. The branch could then not be read, and with `compact` that is all history before it, since the old segments are dropped. This needs two threads that pack at once. Different processes were not affected, and neither was `publish`. Load with `Verify::Now` to see whether a repository is affected. Such a pack can only be replaced from a backup.
- **Fix unfinished backups that looked finished.** `Repository::backup` gave the database its final name before its packs were there. After an error or a stopped process that file could open as a repository without some or all of its history, and the next backup to the same name was refused. Now the name comes last, and the same call makes the backup again. A name that somebody else takes meanwhile is refused and never replaced. **So is an empty file that is there already, for example one from `mktemp`, and a name beside which a `-wal` or `-journal` was left.** v0.7.7 took those. A backup needs hard links, so on FAT or exFAT it now fails, before anything is copied. Make it on another disk, close it and copy all its files. See [what a stopped backup leaves](docs/ordered2.md#repository-packs-and-recovery). Check older backups with `Verify::Now` and compare their heads.
- **Fix writes that were reported as done and that nobody could find.** After another program had removed, renamed or replaced the database or its directory, `publish`, `publish_packed`, `compact`, `branch` and `add_notes` of a repository that was still open went on in the lost file. Everything published after that was gone when the process ended. `Archive::save` and `save_evolution` did the same with sessions. Now each of them gives `NotFound`. On systems other than Unix only a missing file is noticed, not one that was replaced.
- **The same for a lost log.** If only the `-wal` file was removed while a repository or an archive was open, every write said that it was done, and all of it was gone when the process ended without closing the database. Now that is `NotFound` too, and so is a lost `-shm`, with which two processes could write over each other's commits. A refusal that comes after the commit does not mean that nothing was written. Close such a handle in an orderly way: that can still write back what was acknowledged before the log was lost. A database that is overwritten in place is still not noticed.
- **Fix packs that nobody found.** They were named after the path as it was given. After a change of the working directory, or through a symbolic link, `publish_packed` and `compact` put them where the database was not, and said that all went well. After `compact` that was the whole history. Now links are followed when a repository is opened. Packs that an earlier version named after a link are read through that link, until `compact` writes one new pack beside the database. The old ones stay where they were, and you can delete them then. Once this version has written a pack, v0.7.7 can no longer read such a repository through the link. `Pack::path` and `unreferenced` give full paths now.
- **Fix an empty repository in place of a lost one.** When the database file was missing and its packs were there, opening made a new empty one. `unreferenced` then listed the packs, which held the history, as files to delete. Now `Repository::create` refuses with `AlreadyExists` while packs of that name lie there, and `open` says that the database is lost.
- **Fix `unreferenced` naming the packs of another repository.** With `graph` and `graph.v2` in one directory, it listed all packs of `graph.v2` for `graph`, as files to delete. Whoever deleted them lost the packed history of `graph.v2`. Now only files count whose name is exactly that of a pack or of an unfinished file of this repository.
- **Fix unfinished files shared between machines.** On a volume that two containers share, both can have the same process number, and their packs could then mix in the same way. A file that somebody else began is now never written to or deleted. For that, `backup` copies packs in full, also where macOS could share their space.
- Fix the file that a failed pack left behind. A pack that did not fit on the disk kept the space until somebody deleted its `.partial` file. No data was lost.
- **Going on after a restart costs what is new.** The first save of a resumed session or evolution marked every result that it had read back as used, which rewrote most of the file. Now it writes only what is new while there is room. The first save of a process into a full archive still marks all of it once. Resuming an evolution compared each learned graph with the very first one, and now with the one before. See [the figures](docs/performance.md#a-learner-that-is-stopped-and-goes-on). Opening still takes time for every tick, since each learned graph is derived again. What a session read back counts as used once the archive has to drop something, so a full archive keeps what every restart needs.
- Fix publications that rested on the wrong pack. If the callback of `load_mapped` returned another valid pack, or its file had been exchanged, `publish` left out what that pack holds, and the branch could not be read once the right one was back. Now it is written too.
- **`Repository::open` no longer creates a file.** A mistyped path gave an empty repository, and any other SQLite file got three more tables, an ordered1 journal included. Now both are refused, and `Repository::create` makes a new one. Both take the durability, so `open_with` is gone.
- **An archive and a journal leave other files alone.** `Archive::open` and `Journal::open` added their tables to any SQLite file, a repository included, and changed how it is written. Now both refuse a file that holds something else, and an archive from before v0.4.2, before they change anything. They still create a file that is not there. Opening one new archive from several threads no longer fails as locked.
- A path that begins with `file:` is a path everywhere. SQLite read it as a URI and could keep a repository in memory only. `Repository::open` takes no `:memory:` any more, since nothing can be there. Use `create`. The lock of `knotrail live` had the same fault. **If you opened a repository through a name like `file:graph` and it has packs,** they are named after that URI and v0.8 does not find them. Open it once under that name with v0.7.8 and call `compact`. The plain path then works here.
- **A new tick on demand no longer costs the size of the graph.** Each tick marked again every result that was never asked for, which after resuming is all of them. A mark at the last tick now holds for the next ones, and an occurrence that reads its own past and is in doubt already is passed by: at 100,000 such occurrences a tick took 107 ms and now takes 0.007 ms.
- **A change to the past of an evolution costs the ticks that follow, no longer their square.** Each graph that was learned again went through all later ticks once more, although they were in doubt already. With 3,200 ticks another first tick took 9.7 s on one M3 Max and now takes 0.19 s, with the same operations run and the same graphs. Learning forward costs what it did.
- CLI: a plan that is refused for a cycle now names the operations of one cycle, in order. Before, the message also listed operations that only depend on the cycle.

### Changed

- **`Repository::open` and `create` take the durability, and only `create` makes a new file.** `open_with` is gone, and `open` refuses `:memory:`. The reasons are under Fixed.
- **Resuming takes about half of the work or less.** The row of every occurrence was looked up from the root of the graph, a second walk marked each at every tick, and each mark had its own entries in two trees. Now nodes and uses are read side by side in one walk, and marks at every tick are one list. On one busy M3 Max a learner with ten million occurrences opens in about 4 instead of 32 to 43 s, with 30 instead of 189 billion instructions and a peak of 1.2 instead of 2.0 GB. An independent measurement with plain sessions of a million occurrences found 39 and 55 percent of the instructions, and 83 and 85 percent of the memory. Opening still reads the whole graph.
- **The first save after a restart no longer asks the file about every result that was read back,** unless as many were replaced. It sent a statement for each. Now it asks once which ones were replaced. With results of 4 kB and nearly all of them replaced by others it takes longer than before, 175 instead of 56 ms for 20,000. After 20,000 ticks that save took 177 to 182 ms on one M3 Max and now takes 45 to 64 ms, with the same bytes.
- `Journal::read_only` leaves no trace either if the journal's database has a write-ahead log. Every call opens the file anew, so it sees what others have published. Publishing through it is refused as `Unsupported`.
- **A probe reads like the session it probes.** `Probe` and `EvolutionProbe` dereference to `Session` and `Evolution`, so every method that only reads is there, `basis` and `pending` too. The seven copied ones are gone. `Archive` refuses to save a probe, as `Unsupported`.
- `Session`, `Evolution`, `Graph`, `Store`, `Repository`, `Options` and `Budget` implement `Debug`, with pins in hexadecimal. `Body::new` and `export` say what they require.
- **Receipts of a `Panel` over the whole graph are much smaller.** Results that are compared but do not count as evidence are kept as one digest a tick. On TinyStories-1M that is 1.6 KB a tick instead of 99 KB. Old receipts are still read. The panel's version changed, so asking them again is a new judgement.
- CLI: a file of the wrong kind is refused by what it is, with the commands that read it. `publish` no longer adds a journal to a SQLite file that holds something else.
- **Saving very many new results takes less work.** A first save of 500,000 takes 128 instead of 178 billion instructions, and took 14 instead of 29 s on one busy M3 Max. SQLite kept a journal for each row, in a file once it had been large, and its cache of 2 MB was too small for the index. An archive can now use up to 64 MB for that cache, as far as a save or a resumption touches so much.
- **`publish` and `publish_packed` take notes,** and `publish_with` is gone. Before, a commit written straight to a pack could not carry any.
- **Failures say what was wrong.** The message of a `Failure` includes that of its cause, with the path where a file or a pack is missing.
- **Refusals of `compute` say what was wrong and where.** `Refusal::Graph(Missing)` stood for five mistakes. Now `Absent` names the tick, the occurrence, the observation or the released result that is not there. `Stranded` names the occurrence that was given a value and that the new graph lacks, `OtherGraph` means that the session follows another one, and `Foreign` names an operation that asked for a use it does not have.
- **A new reason for a refusal no longer breaks your code.** `Error`, `Failure`, `Refusal`, `Resource`, `Measure`, `Absent`, `Unresumed` and the other types that say why something failed are `#[non_exhaustive]`. So are `compute::Outcome` and, among the modules that were settled for 0.7, `chain::Broken`. A `match` that names every variant needs one more arm.
- **Messages name their cause.** `{error}` tells everything, and `source` goes on behind what the message told, so a report of the whole chain says each cause once.
- **`Operations::waits` can fail,** like `select` and `run`. It returns a `Result`, so wrap what it returned in `Ok`.
- **One `Options` in place of `Limits`, four setters and two extra constructors.** `Session::new`, `Evolution::new`, `Archive::resume` and `Archive::resume_evolution` take it, and `change_options` changes any part of it later. If its closure panics, nothing changes. A budget now holds from the start in all four, so an evolution can be created under one. `Session::within`, `Archive::resume_within` and `Archive::with_budget` are gone. `Session::new` and `Evolution::new` fail with `Refusal`, since a budget can stop them. `Options` is `Clone` and not `Copy`, because it holds the budget. `substitution::Panel` has `options` where it had `limits`.
- **A resumed session keeps the evaluation that its options name.** Before, it was always on demand. Resuming still computes nothing by itself, except what editors need.
- **Both ways to resume fail with `Unresumed`,** which now is an error type with a message.
- **The names that every layer shares are at the crate root:** `knotrail::{Id, Pin, Error}`, without any feature, and `knotrail::pin` with `snapshot`. The old paths in `snapshot` are gone. `identity::Id` is now `identity::Handle` and `Identities::id` is `handle`, because it is not the number of a node.

### New

- **Ask whether a published replacement still holds today.** `substitution::requalify_at` compares a later commit with the same commit with the replacement taken back, under your contract. The answer names the receipt and the commit, and can be kept with `Check::keep` and found with `checks`. A replacement that later edits changed or took back is refused with the reason, a new variant `Displaced` of `substitution::Refusal`. Before, `requalify` always started from the original commit, so an edit made since could not expose a wrong replacement. See [after later edits](docs/substitution.md#after-later-edits).
- **A tolerance for replacements.** `substitution::Tolerant` wraps a `Panel` and lets you say which values are close enough. The verdict is `Verdict::Within`, with the name and version of your terms and the largest difference you reported, and never `Accepted`. A `match` on `Verdict` needs an arm for it, and `Verdict` is no longer `Eq`. See [a tolerance](docs/substitution.md#a-tolerance).
- **The command line tool reads ordered2 repositories.** `inspect` and `audit` take them too, and `log`, `show`, `diff`, `reach` and `why` are new. Before, `knotrail inspect` answered `Unsupported` to a file that the library had written. See [look into a repository](https://github.com/chrishayuk/knotrail/blob/v0.8.0/docs/cli.md#look-into-an-ordered2-repository).
- **`Repository::look`** reads a repository without creating or changing any file. It lends the repository to a closure and hands out no handle, because one that leaves no trace would not see later commits. If another process spoils the read, it reads again. On a file system with coarse times it waits until a write must show. What a stopped process left and only a writer can repair is refused at once, with what to do.
- **A branch can start at any published commit.** `Repository::branch_at` takes the commit and the store that holds it. Before, a branch could only start at the tip of another one, so the guide told you to put a changed past on a branch that nothing could make.
- **Use Knotrail from Python.** A shared library with two C functions, and a Python package on it that needs only the standard library. Operations are Python functions. It reads the declared fixtures and gives the same values and causes as Rust in the goal 4 sequence, and the same values as a plain Python evaluation that shares nothing with the engine. Neither is published yet. The guide also says [what an accelerated operation has to promise](docs/bindings.md#a-contract-for-accelerated-operations).
- **Ask an `ordered2` graph what reaches what.** `ordered2::analysis` lists all that some occurrences depend on or all that depends on them, finds the shortest way from one to another, and puts a graph in an order in which everything comes after what it reads. The caller says which uses count and how many may be read. See [what reaches what](docs/ordered2.md#what-reaches-what).
- CLI: `live reach` lists what an operation depends on and what depends on it, and `live why` shows the shortest way between two.

### Tests and documentation

- **A pretrained model that learns while it reads.** The new example `trained_learner` in `qualify/larql` runs TinyStories one token at a time and learns weights on uses from every token. It is killed, goes on, corrects its past and branches, and equals plain loops with LARQL bit for bit. It predicted one text better than the trained model and another one not. It is a demonstration, and few mistakes of the engine would show in it. See [what it showed and what not](docs/performance.md#a-trained-model-that-learns-while-it-reads).
- **Qualification notices mistakes that change no value.** The learner on TinyStories noticed one of four faults that a review planted in the engine, since nearly all of its operations run anew at every tick. `knotrail_qualify::expect` now lets a consumer count its own runs and give every result a key made of the graph and of its own reference's values. So the runs that the engine reports, where it ran something, and what its causes cover are compared with something that is not the engine. The tests in `qualify/tests/faults.rs` do that on a small learner without weights, which has what the one on TinyStories lacks: ticks that teach nothing, lessons that are taken back, an operation that no token reaches, one that nobody reads, a watcher, and corrections and questions right after a restart. CI runs them. The learner on TinyStories counts its runs itself as well, and checks that each step of learning lowers the loss it was taken on, which a learner that walks uphill passed before.
- Build tests with a little optimisation, and give CI 45 minutes. macOS jobs were cut off at 20 without a failure.
- Draft a [specification](docs/specification.md) of what v1.0 would promise. It names the test behind each promise, and says plainly which have none. It promises nothing until v1.0. A second page says [where the ten goals stand](docs/acceptance.md).
- Say [in which order to publish and to save](docs/compute.md#memory-and-restarts), and what to do after a stop in between. Two programs written from the documents alone had not found it.
- Specify [how a cause is built](docs/causes.md), byte for byte. A fixture holds 82 causes and provenances, and a Python reader computes them without the Rust code. No cause changes.
- Say in [one place](docs/adopting.md#replace-your-own-graph-structures) which modules are settled and which are experimental. Several guides contradicted it, each other or the code.
- Say which figures of the documents are single runs by hand, and measure again those that a reader can repeat. The counts of [the learner](docs/performance.md#a-learner-that-is-stopped-and-goes-on) came out as written. Its times did not: opening took less than the tables said, down to a seventh, and the first save after 20,000 ticks three times as long. A [test](qualify/tests/documents.rs) holds four statements of the documents against the files they speak of.
- Measure what a step costs in graphs of different shapes. The [example](qualify/examples/shapes.rs) builds a chain, a fan-in, a fan-out, a session on demand, a resumed one and a burst of changes at any size, and prints for each step the counts next to the time and the peak of memory, so that a cost of what is held shows as a time that grows where the counts do not. It found that a tick on demand cost the size of the graph.
- Check incremental execution on random histories with an evaluator that takes only the names of a few types from the engine. After every step [the test](qualify/tests/histories.rs) compares a plain evaluator, a cold session, a strict one, one that stops where values stay the same, one that is saved and resumed and one that goes through probes, refusals and stops, at every tick and occurrence. A failure names the seed, the step, the commit and what each of them sees.
- The random histories also run sessions that compute on demand: what such a session shows must be right, and a model of the test says which results it must leave in doubt and how many a call puts in doubt.
- Check evolutions on random histories too: operations learn edits that add and remove occurrences and uses, and a plain evaluator that applies them itself, a cold run, a live one, saved and resumed ones and one resumed on demand must agree on results, causes, the commit of every tick and the learned graphs. A second test takes up files that v0.7.7 wrote and continues them. It needs such files and is run by hand. These histories have at most 12 occurrences and compare refusals only as refused or not. Three of twelve planted faults went unnoticed, in what an archive keeps, in what kind of session it holds and in files beside a repository.
- Measure whether a step of a session costs what it affects or what the session holds. The [example](qualify/examples/held.rs) counts operations examined, uses read and operations run next to the time, for a session of any size.
- **Show a learner that goes on after it was killed.** It keeps everything in Knotrail, changes weights and adds inputs, and every tick and graph equals a reference without the engine bit for bit, across processes, branches and corrections. A tick and a save cost what is new. Opening costs the whole graph and every tick before. See [the ten steps and the figures](docs/performance.md#a-learner-that-is-stopped-and-goes-on).
- Read, walk, edit and recover a graph larger than memory: 40 million nodes in a file of 7.4 GB, within 2 GB, in single runs by hand. A full audit did not fit there. See [the figures](docs/ordered2.md#measurements).
- **Test what storage does when things fail.** The process is killed, or fails, at every system call of publishing, compaction, backup and saving. Files are damaged, lost or locked, and a disk is full. Random histories are compared with a plain model after each step, and the Python reader reads the same repositories. See [what faults do](docs/ordered2.md#what-faults-do).
- Test four promises that no test held, or only by chance, among them that a stale writer is refused and that a change is followed no further than needed.

## [v0.7.8](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.8) — 2026-12-27

Fix storage that said it was done when it was not. Anyone who uses `ordered2::Repository` or `compute::Archive` should upgrade. The API is that of v0.7.7, and files go from one version to the other. A repository that is used through a symbolic link does not go back, see below. **`Repository::backup` now needs a file system with hard links, so not FAT or exFAT.**

- **Fix packs that were damaged and reported as published.** `publish_packed` and `compact` wrote to a file named only after the process. Two open repositories on one database in one process could write into the same file, and both said that all went well. The branch could then not be read, and with `compact` that is all history before it. This needs two threads that pack at once. Different processes were not affected, and neither was `publish`. Load with `Verify::Now` to see whether a repository is affected. Such a pack can only be replaced from a backup.
- **Fix unfinished backups that looked finished.** `Repository::backup` gave the database its final name before its packs were there. After an error or a stopped process that file could open as a repository without some or all of its history. Now the name comes last, and the same call makes the backup again. A name that somebody else takes meanwhile is refused and never replaced. **So is an empty file that is there already, for example one from `mktemp`, and a name beside which a `-wal` or `-journal` was left.** v0.7.7 took those. It needs hard links, so on FAT or exFAT a backup fails as `Unsupported` before anything is copied. Make it on another disk, close it and copy all its files. See [what a repository guarantees](https://github.com/chrishayuk/knotrail/blob/v0.7.8/docs/ordered2.md#files-of-a-repository).
- **Fix writes that were reported as done and that nobody could find.** After another program had removed, renamed or replaced the database, its directory, its `-wal` or its `-shm`, a repository that was still open went on in the lost file. Everything written after that was gone when the process ended. `Archive::save` and `save_evolution` did the same with sessions. Now each of them gives `NotFound`. A refusal that comes after the commit does not mean that nothing was written. On systems other than Unix only a missing file is noticed. A database that is overwritten in place is not noticed.
- **Fix packs that nobody found.** They were named after the path as it was given. After a change of the working directory, or through a symbolic link, `publish_packed` and `compact` put them where the database was not, and said that all went well. Now links are followed when a repository is opened. Packs that an earlier version named after a link are read through that link, until `compact` writes one new pack beside the database. The old ones stay where they were, `unreferenced` does not list them, and you can delete them then. **Once this version has written a pack, v0.7.7 can no longer read such a repository through the link.** It reads it by the path of the file after a `compact`. `Pack::path` and `unreferenced` give full paths now.
- **Fix an empty repository in place of a lost one.** When the database file was missing or empty and its packs were there, opening made a new empty one. `unreferenced` then listed the packs, which held the history, as files to delete. Now that is `NotFound`.
- **Fix `unreferenced` naming the packs of another repository.** With `graph` and `graph.v2` in one directory, it listed all packs of `graph.v2` for `graph`, as files to delete. Now only files count whose name is exactly that of a pack or of an unfinished file of this repository, so it can list fewer files than before. It lists the leftover journal of an unfinished file too.
- **Fix publications that rested on the wrong pack.** If the callback of `load_mapped` returned the pack of another repository, `publish` took what is in it for published here. The branch could not be read after a restart. Now such a pack counts as nowhere: what it holds is written again, and a merge that needs it is refused.
- **Fix databases that were only in memory.** SQLite reads a path that begins with `file:` as a URI. With `file:graph?mode=memory`, `Repository`, `Archive` and `Journal` said that everything was written, and it was gone when the process ended. Now such a name is refused when it is opened, and so is an empty path. A URI that names a file still opens it, with the packs that v0.7.7 named after the URI. As with a link, v0.7.7 cannot read the repository through that name any more once this version has written a pack. Call `compact` once through that name, and the plain path works in both versions. Until then the plain path does not find those packs, also not to tell that a database was lost. `backup` refuses such names and `:memory:`: use a path. The name `:memory:` still gives a repository in memory. Do not call `publish_packed` or `compact` on that, since their packs are files.
- Fix opening one new repository or archive from several threads or processes at once. Some of them failed because the database was locked. Now they wait for each other, for up to five seconds. Not so with a URI that says `cache=shared`.
- Fix unfinished files shared between machines. Two containers on one volume can have the same process number. A file that somebody else began is now never written to or deleted.
- Fix the file that a failed pack or backup left behind.

## [v0.7.7](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.7) — 2026-12-27

Fix what a review of the whole engine found. Anyone who uses `Session::skip_provenance`, `Repository::publish`, `Repository::compact` or a full `Archive` should upgrade. Files and saved sessions go from v0.7.6 to this version and back. The API only gains, but `merge` of a commit with itself is a different error.

The five settled modules are now promised for every 0.7 release, no longer for every 0.x. v0.8 will remove what something newer replaces. See [what you can count on](docs/adopting.md#replace-your-own-graph-structures).

- **Fix wrong results after `Session::skip_provenance`.** What a use depends on can follow from the declaration of its target. After an edit changed only that declaration, readers kept the result from before. Now they are looked at again. Sessions that did not call `skip_provenance` were not affected.
- Fix the work done when an edit adds a use that depends on history. With `skip_provenance` and either a bound on logical work or evaluation on demand, results behind the new use were computed again or put in doubt. Now only their provenance is looked up.
- **Fix publications that could not be read again.** `Repository::publish` left out what a commit shared with something in memory that was never published, such as a trial that was dropped. Publishing succeeded, and the branch could not be opened after a restart. Now that is written too. `verify_history` on a freshly loaded store tells whether an existing repository is affected.
- **Fix a compaction that could lose data of an honest branch.** A commit made by hand could name the upper part of another map as a leaf, or as its list of changes. `compact` then left out what is below it, also for the branch it belongs to. `Repository::compact` drops the old segments after that.
- **A save into a full archive writes only what is new.** Before, every save after the archive had reached its limit wrote all results again, and `Archive::with_most_written` refused them. Replaced results now go first, as the guide said. A result that found no room is written once there is some.
- A later save no longer counts all saved ticks unless somebody else wrote to the file. With 400,000 ticks that took about 20 ms each time.
- A change no longer looks through all remembered results, or copies the list of all operations that read an earlier tick. Both made small changes slow in large sessions.
- Fix the index of `Outgoing` after a panic in the callback of `update` or `remove`, or in the iterator of `restore`. It agrees with the uses again however an edit ends.
- An insertion into the row of occurrence zero is refused even if the same commit takes it back. The Python reader refused such commits already.
- `merge` of a commit with itself is `Error::Invalid`, no longer a conflict.
- A merge is refused as missing a parent unless all its parents are published.
- A segment no longer holds chunks that its commit does not need. A removal that lowered a tree left some behind.
- `Postings::remove_and_release` no longer makes the table grow when the value is not there.
- `chain::Broken` says which error a line gives that leaves the nodes and comes back. It is `Starts`, not `Incomplete`.
- **Qualify incremental execution on a real model.** On TinyStories 1M, 8M and 33M, exchanging the operands of any addition runs one operation, and every result equals a cold run bit for bit. The plain loop is faster on 1M when a change reaches much of the model. See [the figures](docs/compute.md#on-a-real-model). The checks are in a crate of their own that is not published and works for any consumer.
- **Both directions of a graph in one structure.** `linked::Linked` changes outgoing and incoming uses together, takes each change back exactly, and closes a temporary region with its new numbers. It needs no feature. See [both directions together](docs/architecture.md#both-directions-together).
- Add `Linked::can_close`, to ask everything that belongs to a region before changing any of it.
- **Attributes with their index.** `attributes::Attributes` keeps the values of nodes and finds the holders of a value. It takes changes back exactly and closes a region, with values that refer to other nodes. See [attributes](docs/architecture.md#attributes-and-who-holds-a-value).
- **Ids that are never given again.** `identity::Identities` tells whether a node is still the same one after its number changed or was reused. See [ids](docs/architecture.md#ids-that-outlive-a-number).
- Add `Incoming::take`, `remove_where` and `any`, and `Renumbering::range`.
- **Conclusions about absent things, through undo and reused numbers.** New tests cover `watch` together with `undo::attempt` and `compact::keep`. They found nothing to fix in the code. See [what the caller has to do](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#what-a-conclusion-rests-on).
- Say in the documentation of `forget` that conclusions which rest on the forgotten one have to be ended first.
- CLI, found in review: `live` says why the engine refused in a sentence, with the name of the operation, where it printed `Graph(Missing)` or `Budget(Logical, Operations)`. A refused `publish` no longer leaves an empty journal behind. The check of a plan for cycles looks at each read once, where a chain of 4,096 operations took seconds. The guide no longer says that a plan may drop an operation that was corrected.
- MCP server, found in review: a graph and the directory now have a size that a model cannot pass, where each call got slower with every tick without end. A message that is too long is answered and no longer ends the server. A tool refuses fields that it does not declare, a weight where it would be ignored, and no longer answers an answer. The list of known graphs names only graphs.
- VINDEX3 import, found in review: numbers are read as the nearest binary64, where about one in ten was off by the last bit. It now refuses a whole number that fits neither `u64` nor `i64`, a name given twice at any depth, operation numbers from 2^31 on, a pipe in place of a file, and a colon in a file name. What an object says besides its encodings is refused next to a program and listed in a catalogue. An object and encoding are matched as two parts, not as a joined name.
- Import VINDEX3 containers without copying their weights, in crates of their own that are not published yet. An import is a catalogue, a declared program, executable or qualified, and each stage has to be shown. See the [guide](docs/importing.md).
- Begin an MCP server that gives a language model a graph that computes, also in a crate that is not published. The small local models that tried it did not get better. See its [measurements](mcp/README.md).
- Run the `evolve`, `outgrown`, `saving`, `scale` and `trials` examples in the check, which only compiled them before. Remove a step that ran no test, fail if the dependency listing itself fails, and check the declared minimum Rust version in CI.

## [v0.7.6](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.6) — 2026-12-26

Stop following a change where values stay the same. Files, saved sessions and all of the API stay compatible.

- **Stop early.** After `Session::skip_provenance`, a change ends where it leaves a value as it was. With a million operations behind such a value the engine examines 1 instead of 1,000,001. Nothing changes for sessions that do not ask for it. See [when it applies and what it costs](docs/compute.md#stopping-where-values-stay-the-same).
- **Those who depend on history are still told.** Provenance that a use depends on stays exact. `Session::find_provenance` works out any other when asked, and `Session::trace_provenance` goes back to keeping all of it.

## [v0.7.5](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.5) — 2026-12-26

Create and resume a session under a budget. Files, saved sessions and all of the API stay compatible.

- **Bound the start as well.** `Session::within` and `Archive::resume_within` count every use that they look at and can be stopped before each row. `Session::new` and `Archive::resume` work as before, without a bound.
- **Resuming an evolution is bounded from its first step.** `Archive::with_budget` now covers creating its session too, as a call of its own. A bound on physical reads that is lower than the number of uses is therefore refused where it was not before.
- **Creating a session lists nothing first.** It takes no more memory than the session keeps.
- Record [how QLM's rule for ended observations runs on the engine](docs/compute.md#evidence).

## [v0.7.4](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.4) — 2026-12-26

Remember many conclusions that rest on something absent in the memory of a set, and hold a call to a ceiling on memory. Files, saved sessions and all of the API stay compatible.

- **Conclusions under a rule.** `watch::Ruled` keeps conclusions of one kind and works out from a `Rule` which of them rest on a change. `watch::Watches` stores that for each, which takes far more. See [what a conclusion rests on](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#what-a-conclusion-rests-on).
- **A stop takes effect while the first tick is planned.** The engine listed all operations before it first asked `Budget::stop`. With a million of them that took over 100 MB. It now asks before each.
- **A ceiling on memory.** An [example](examples/ceiling.rs) ends calls once the program holds more than allowed, and [measures](docs/performance.md#a-ceiling-on-memory) by how much they pass it.

## [v0.7.3](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.3) — 2026-12-26

Know and limit what saving a session writes. Files, saved sessions and all of the API stay compatible.

- **See what a save wrote.** `Archive::written` counts ticks, results and encoded bytes of the latest save.
- **Limit it.** `Archive::with_most_written` refuses a save before it writes more. The file stays as it was, and the session can be saved again.

## [v0.7.2](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.2) — 2026-12-26

Rely on five modules for good, and ask when something was observed. Files, saved sessions and all of the API stay compatible.

- **Five modules are settled.** Code that uses `incident`, `outgoing`, `undo`, `rows` or `chain` keeps compiling and means the same in every 0.x release. They have not changed since they came out, and QLM runs on them. See [what you can count on](docs/adopting.md).
- **Ask when something was observed.** `Session::observed` lists every tick at which an occurrence was observed, with the value and whether it still counts. That is what `withdraw` and `reinstate` need.
- Bring the [list of what QLM needs](roadmap.md#what-qlm-needs-next) up to date.

## [v0.7.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.1) — 2026-12-26

Try a change on a graph that edits itself, and name how single operations are carried out. Files, saved sessions and all of the API stay compatible.

- **Try what would be learned.** `Evolution::probe` makes any changes, follows the graphs that operations would edit, lists every value that differs, and takes all of it back. See [trying a change](docs/compute.md#trying-a-change).
- **Name the method of one operation.** With `Operations::method`, another kernel or memory layout runs only its own operations again, and what follows from them, instead of everything. See [which method made a result](docs/compute.md#which-method-made-a-result).
- **Refuse early when too much would stay.** `compact::keep_at_most` stops once more nodes would have to be kept than allowed, before it builds its table.
- [Measure what a trial costs](docs/performance.md#trying-a-change-and-taking-it-back): it follows what a change reaches and not the size of the graph.

## [v0.7.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.7.0) — 2026-12-26

Correct an earlier step without running everything again, keep results whose operation had not looked at what changed, and try any change before making it. Files, saved sessions and the supported API do not change. The experimental `compute` API does.

- **Correct an earlier step.** `replay::Replay` keeps a history of steps that share one state, and after a correction runs again only those that it reaches. All or nothing, with bounds, a stop and a trial. It needs no feature. See [correct an earlier step](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#correct-an-earlier-step) and `cargo run --example correction`.
- **Keep what was not looked at.** The engine notes which inputs an operation looks at. If only others change, the result stays, and the trace says `Outcome::Unread`. Nothing has to be declared. See [inputs that were not looked at](docs/compute.md#inputs-that-were-not-looked-at).
- **See what a result rests on.** `Session::basis` lists every use, what it gave, whether it was looked at, and what was found under each topic.
- **Walk with a bound.** `walk::walk` visits what some nodes reach in one of three orders, asks before each step and can end early. See [what some nodes reach](docs/architecture.md#what-some-nodes-reach).
- **Try a change and take it back.** `Session::probe` applies any changes, lists every value that differs, and leaves the session as it was. See [trying a change](docs/compute.md#trying-a-change) and `cargo run --example vote --features compute`.
- **Say that evidence is insufficient.** A trial of a replacement can now end in a third verdict besides accepted and rejected, with a reason in the consumer's words. It is never published. `Panel` reaches it when there was nothing to compare or when what reads the region had a value in too few ticks. See [contracts](docs/substitution.md#contracts).
- **Changed:** `Input::read` and `Input::history` are methods now: write `input.read()` instead of `input.read`. A `match` on `Outcome` needs an arm for `Unread`.
- **Changed:** the roadmap counts [Goals 1 to 10](roadmap.md#goals), apart from version numbers.
- **Changed:** in `substitution`, `Contract::accepts` is now `judge` and returns a `Verdict`. `Trial::is_accepted()` is now `verdict()`, and `Receipt::is_accepted` is `verdict`. `Panel` has a new field, `needed`. With 1, agreement on nothing but waiting no longer accepts, and with 0 it does as before. A panel with nothing to compare returns a verdict instead of an error.
- **Changed:** receipts have a new format, which ends with a digest. Those already stored are still read and mean the same. Earlier versions cannot read the new ones: once a repository holds one, they cannot list any of its receipts.
- Fix `Session::spent` after a `withdraw` or `reinstate` that was refused at once. It told what the call before had spent.
- **Handle failures with `?`.** Every failure type of the library now has a message and implements `std::error::Error`. That of a `compute` or substitution refusal needs a reason that can be displayed.
- Start the [guide](docs/getting-started.md#write-a-program-that-recalculates) with a program that recalculates. Its versions are now checked.
- Pack [Workbench for download](workbench/README.md#get-the-app), for Apple silicon and Intel. The first archive is on the v0.6.1 release page.

## [v0.6.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.6.1) — 2026-12-26

Let a computation depend on something being absent, run operations strictly in turn, and need less memory when postings shrink. Files, saved sessions and the supported API do not change.

- **Watch a topic.** An operation can depend on what is found under a topic anywhere in the graph, or on finding nothing. A commit that puts something there wakes it, without a use between them. See [conclusions that rest on absence](docs/compute.md#conclusions-that-rest-on-absence) and `cargo run --example blockers --features compute`.
- **Run strictly in turn.** With `set_schedule(Schedule::OneByOne)` nothing is asked about an operation, not even its cost, before the one ahead of it has its result. Results and logical charges are the same as in waves. See [what a consumer can rely on](docs/compute.md#time).
- **Shrink `postings` and `holders` without extra memory.** Pruning, and removing the last owners, could need up to 19% more than QLM's own index at the peak. Two owners now need no memory of their own, and freed places need no list.
- Add `Postings::insert_all`, which makes room by itself.
- Write down what a consumer can rely on about purity, order, failure and stopping.
- **Experimental API:** `compute::Wait` has a new variant, `Topic`. A `match` on all variants needs another arm.

## [v0.6.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.6.0) — 2026-12-26

Remove what kept QLM from giving up its scheduler, its cycle check and its posting indexes, and need less memory. Files and the supported API do not change. One experimental trait does.

- **End a `compute` pass at the first refusal.** An operation that failed did not keep the rest of its wave from running. Now nothing is asked of the consumer after it with one worker, and nothing later in the order begins with several. The first refusal in the order is reported either way.
- **Store owners compactly in `postings` and `holders`.** Building either needs no more memory at the peak than a table of trees in the sizes tested, and less than half with one owner for each value. [Figures](docs/architecture.md#values-in-order-of-arrival).
- Add `Postings::bucket`, `remove_and_release`, `reserve` and `try_reserve`.
- **Breaking, experimental:** `acyclic::Dependencies` has `resident` in place of `is_planned`. Return `None` where that was true, and otherwise a compact key for the node, which the check then stores instead of its full name.
- Need less than half the memory for the first tick of a `compute` session: 731 bytes for each small operation instead of 1,584, graph included. What a session keeps besides the graph fell from 396 to 258. Runs take slightly less time. [Measurements](docs/performance.md#memory) and the new `memory` example show both, and how computing in parts lowers the peak further.

## [v0.5.4](https://github.com/chrishayuk/knotrail/releases/tag/v0.5.4) — 2026-12-26

Stop large `compute` calls sooner. The supported API and files do not change.

- Ask `Budget::stop` between the steps of the engine's own bookkeeping as well. With a million operations a stop could go unnoticed for 467 ms. Measurements show [how soon a stop takes effect](docs/performance.md#how-soon-a-stop-takes-effect).

## [v0.5.3](https://github.com/chrishayuk/knotrail/releases/tag/v0.5.3) — 2026-12-26

Make repeated ordered2 reads fast again. The supported API and files do not change.

- Walk through `Graph::rows` in 13 to 22% less time on a real graph. Version 0.5.2 had made such walks 14 to 22% slower there, which its notes did not say. They now take slightly less than in 0.5.1. On a synthetic graph with scattered uses they still take about 10% more.
- Explain [why a chunk holds 32 entries on average](docs/ordered2.md#why-32-entries-per-chunk), with measurements of 16 to 128.

## [v0.5.2](https://github.com/chrishayuk/knotrail/releases/tag/v0.5.2) — 2026-12-26

Specify ordered2 in full, carry existing histories over to it, and refuse a change without looking at the whole graph. The supported API and files do not change.

- Carry an ordered1 history over to ordered2 commits with `Migration` or `knotrail migrate`. Every revision still gives back the same bytes. See [carrying a history over](docs/ordered2.md#carry-a-history-over). Experimental, like ordered2.
- Describe [every byte of ordered2](docs/ordered2-format.md), with a pinned history and a second reader in Python that was written from that page. The bytes are the same as before and can still change.
- Refuse an ordered2 commit that names a parent twice when reading it, and an edit that sets a row for occurrence zero. Preparing the first was refused before.
- Refuse an ordered2 map whose chunks do not follow each other in key order. A forged one could keep `verify_history` or a commit busy without end and take ever more memory. Refuse entry counts that do not fit in 64 bits.
- Take back a `compute` correction or revision completely if the consumer's code panics. A panic in `Operations::size` could leave a result of a replacement in place that never happened.
- Run `compute` calls in about 30% less time, by opening each chunk of a graph once per pass. `Graph::rows` now reads nothing until a row is asked for.
- Take a refused `compute` tick back without looking at the whole graph. With a million operations that took 131 ms and now takes 0.08 ms. `Session::pending` looks only at occurrences that have waited, not at all of them. See [one small change in a graph of any size](docs/performance.md#one-small-change-in-a-graph-of-any-size).
- `Spent::undone` also counts what a refused observation took back.
- Hold results in less memory, about a fifth less at the peak with many small operations.

## [v0.5.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.5.1) — 2026-12-26

Try a change before making it, and bound all of the work it takes. The supported API and files do not change.

- Show how to [wait for something that is nowhere in the graph and let a loop come to rest](docs/compute.md#loops-and-absent-things), with the [clinics example](examples/clinics.rs).
- Count and bound the rest of what a `compute` call does: comparing commits, searching for delays and building the commits of an evolution. A stop now ends those too. **Physical reads are higher than before**, so raise a tight physical bound. Logical figures are the same.
- Bound what it takes to derive a saved evolution again with `Archive::with_budget`.
- Try another plan on the history of a live graph with `knotrail live try` or **Try Another Plan…** in Workbench. It lists what would change and saves nothing. See [trying a plan](docs/cli.md#try-a-plan-first).

## [v0.5.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.5.0) — 2026-12-26

Replace part of a graph, with evidence and a way back. The supported API and files do not change. Everything here is experimental.

- Try a smaller or cheaper replacement for any region of a graph with `substitution`, under a contract that you supply. The verdict, the edits and what the contract saw are published with the commit. When something new turns up, repeat the trial. See [the guide](docs/substitution.md) and `cargo run --locked -p knotrail --example substitute --all-features`.
- Take back one commit and keep what came later with `ordered2::revert`.
- Keep notes beside commits in an ordered2 repository with `publish_with` and `notes`. Older repositories get the table when the first note is written. Versions before v0.5 ignore it.
- List every resource that the commits you keep still need with `substitution::resources`.
- Report a conflict in `ordered2::merge` when one side removed an occurrence with its row and the other declared it again with no uses. **The old row used to come back without a word.** Only occurrences that were removed and declared again are affected.

## [v0.4.2](https://github.com/chrishayuk/knotrail/releases/tag/v0.4.2) — 2026-12-26

Saving a session no longer slows down as it grows, and Workbench runs live graphs. Existing APIs and supported files do not change.

- Run live graphs in Workbench: create the shop or open a directory from `knotrail live`, run ticks, change the past and see what waits. It uses the CLI's own code, so both can take turns on one graph. See [the walkthrough](workbench/README.md#run-a-graph-yourself).
- `knotrail live` marks inputs with `is_input`.
- Save a `compute` session by writing only what is new since the last save. After 10,000 ticks that took 5 ms where it took 9 seconds. **Files move to a new layout at the next save.** Sessions from earlier versions open, and earlier versions refuse the new layout. Copy the archive first if you may go back. See [saving](docs/compute.md#memory-and-restarts) and [the measurements](docs/performance.md#saving-a-session).
- Drop superseded results before those that hold when an archive is full.
- Leave a session or evolution as it was when an operation panics. An observation used to stay behind, and later ticks were refused.
- Refuse to save the session of an evolution as a plain one. It resumed without the learned edits.
- Replace a damaged result also after a save has failed.
- Keep one row of values per owner in one array with `rows::Rows`. Experimental.
- Find the owners of a value and keep values in the order of their arrival with `postings::Postings`. Experimental.
- Give names numbers and tell whether they still mean the same in a copy with `names::Names`. Experimental.
- Record how operations that wait compare with [QLM's own waiting requests](docs/compute.md#evidence).

## [v0.4.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.4.1) — 2026-12-26

Structures for applications that keep their own graph, without a feature or dependency. [The guide](docs/adopting.md) says which of your own code each replaces. Nothing that exists changes.

- Put nodes in the order that their links give, or learn why they are not in one line, with `chain::follow`. Experimental.
- Keep part of the newest nodes of a graph with everything they reach, and close the gaps in their numbers, with `compact::keep`. Experimental.
- Find the conclusions that a change affects, including those that rest on something being absent, with `watch::Watches`. Experimental.
- Make edits in place and take them all back after an error, a panic or a full journal with `undo::attempt`, for any structure that can undo its own edits. Experimental. See [edits that can be taken back](docs/architecture.md#edits-in-place-that-can-be-taken-back).

## [v0.4.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.4.0) — 2026-12-26

Controlled incremental execution. The supported API, ordered1 files and journals are those of v0.3. The experimental `compute` API changes in ways that need small edits, named below. Saved sessions from v0.3 still open.

- Let each use say whether its reader depends on a value alone or also on how it came about, with `Operations::dependence`. It replaces `is_transparent`, which decided for all readers of an operation at once. **Go through every use when you upgrade.** A use that depends on history now also notices changes behind results that were kept, so returning `Dependence::Value` only where you returned true can run more than before. Return it wherever an operation needs nothing but the value. A kept result now shows its new `Session::provenance` when only the evidence changed. Add an arm for `Outcome::NewProvenance`, and build an `Input` with `Input::new`. See [values and evidence](docs/compute.md#values-and-evidence).
- Move a live graph to another plan with `knotrail live revise`, and audit how a value came about with `"fingerprint"`.
- Bound what a call to a `compute` session may take, everything it wakes included, and stop it at any time. Logical figures are the same whatever is cached, and physical ones show what was really done. A refused call changes no result. Build a `Call` with `Call::new` in your own tests, since it has a private field now, and add arms for `Refusal::Budget` and `Refusal::Stopped`. See [budgets](docs/compute.md#what-a-call-may-spend).
- Refuse a `knotrail live` change that takes too much with `--most`, and see what each change `spent`.
- Read the outgoing uses of an owner by relationship with `outgoing::Outgoing`, counting repeats and misses, from any slot and with exact undo. It needs no feature and no dependency, and is experimental. See [outgoing uses](docs/architecture.md#outgoing-uses-by-relationship).
- Find operations whose held results a run from nothing would not give, such as after a wrong `Dependence::Value`, with `Session::check`, `Evolution::check` and `knotrail live check`.
- Find the owners of a value by attribute with `holders::Holders`, with exact undo. Experimental. See [owners of a value](https://github.com/chrishayuk/knotrail/blob/v0.7.7/docs/architecture.md#owners-of-a-value).
- Check before writing whether planned dependencies would close a cycle with `acyclic::closes_cycle`, paying for each step. Experimental. See [the check](docs/architecture.md#would-a-plan-close-a-cycle).

## [v0.3.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.3.1) — 2026-12-26

- Draw the icons in `knotrail view` pages at their proper size in Chrome. Pages written by earlier versions keep the fault, so write them again.

Nothing else changes. The API, file formats, journals and commands are those of v0.3.0.

## [v0.3.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.3.0) — 2026-12-26

Graphs can now wait for what is missing and change themselves. Both are part of the experimental `compute` feature. The supported snapshots, journals and API of v0.1 and v0.2 are unchanged.

- Try both from the command line with `knotrail live`. Observe, withdraw and correct values in a JSON plan, one process per step. See the [walkthrough](docs/cli.md#run-a-graph-that-waits-and-changes).
- Choose **Learn → Waiting and changing** in Workbench to replay that session.
- Let operations edit the graph they run on. `compute::Evolution` applies what a tick proposes from the next tick on, derives later graphs again when the past changes, and resumes from the first commit and the evidence. Existing sessions and archives are unaffected. See the [guide](docs/compute.md#operations-that-edit-the-graph) and the supply chain example.
- Let operations wait. A pending operation has a status and a cause, survives a restart, and completes in the same call as whatever it waited for, along with everything downstream. Observations can be withdrawn and reinstated. Consumers that match `compute::Read` or `compute::Outcome` exhaustively need a new arm. See the [guide](docs/compute.md#operations-that-wait) and the approvals example.
- Read the uses of a target in order of arrival with `incident::Incoming`. It needs no feature and no dependency, and is experimental. See [ordering](docs/architecture.md#five-orders).
- Measure waiting and learning at any size with the [rates example](docs/performance.md#waiting-and-learning).

## [v0.2.1](https://github.com/chrishayuk/knotrail/releases/tag/v0.2.1) — 2026-12-25

- Learn [41 graph operations](docs/operations/README.md) through a six-station grid, plus spreadsheet, build and supply chain recipes.
- Choose **Learn → Grid operations** in a locally built macOS Workbench. Replay ten recorded Rust steps and query the original grid live without changing your open graph.
- Run the incremental example to compare disjoint branches, restore a prior revision, resume in a separate process and correct an earlier observation.
- Check the tutorial recording, inspection snapshot and six bounded queries in CI. The Rust API, storage formats and default features remain unchanged. Incremental execution remains experimental.

## [v0.2.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.2.0) — 2026-12-25

First version on crates.io. The supported storage bytes, journals and API of v0.1.0 still work. Everything new is an addition, and the experimental features are off by default.

- Hash each published snapshot once and use CPU SHA-256 instructions where available. Revisions of 100,000 nodes publish about 2.4 times faster. The ordered1 bytes and journals are unchanged.
- Add `Snapshot::identify` to compute a root and validate structure in one pass.
- Add the experimental `ordered2` feature with incremental commits, branches, merges, typed properties, stable edge identities, memory-mapped packs and backup. Its bytes will change. See the [design](docs/ordered2.md).
- Add the experimental `compute` feature. It runs consumer operations over ordered2 graphs and recomputes only what a change can reach, on demand if asked, and continues after a restart. See the [guide](docs/compute.md).
- Adopt a revised [roadmap](roadmap.md) that separates generic execution from consumer operations.

## [v0.1.0](https://github.com/chrishayuk/knotrail/releases/tag/v0.1.0) — 2026-12-25

First public engineering preview.

- Traverse ordered resident rows with a dependency-free Rust library and a fallible observer.
- Encode and validate immutable ordered1 snapshots with provenance and forward and inverse indexes.
- Publish full snapshots to a private SQLite journal, audit history and restore a pinned revision.
- Inspect bounded Cypher-style patterns and export a portable HTML view with the CLI.
- Build a native macOS 14+ Workbench with a statically linked Rust engine.

The API and storage profile are experimental. The journal supports linear history. Workbench edits stay in memory until saved to new snapshots. See [compatibility](docs/conformance.md) and the [roadmap](roadmap.md).
