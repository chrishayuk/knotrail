# ordered2 storage

**Knotrail is pre-1.0. The on-disk format may change between releases. Keep backups of important work and consult the [migration guide](cli.md#files-of-earlier-versions) before upgrading.** Enable the `ordered2` feature to use it, and `sqlite` for the repository on disk. The stability of the format, the correctness of the computation and durability are [three things](adopting.md#replace-your-own-graph-structures). It is the one storage format of the engine.

ordered2 writes only the parts that a commit changed and keeps the rest shared between revisions. It has branches, merges, typed properties and edge identities that survive edits.

## What it must provide

| Requirement | Design | Evidence |
|---|---|---|
| Stable occurrence and edge identity | Every use has its own ID. Its slot is a position, not an identity | Moves and equal siblings keep separate IDs |
| Identity, content and location kept apart | IDs name things, digests name content, segments hold positions | Compaction moves every object and changes no commit |
| Ordered dependencies with repeats | Rows are keyed by owner and slot | A loaded graph [reads and walks as it was declared](../tests/ordered2_load.rs) |
| Immutable, independently verifiable segments | One digest covers a directory of object digests | Every changed byte is refused |
| Sharing across revisions | Canonical maps cut into content-addressed chunks | [Measured below](#measurements) |
| Several parents | A commit names up to 16 ordered parents | Merge tests |
| Typed properties | Seven value types with canonical order | Property tests |
| 64-bit addressing | All positions, counts and lengths outside a chunk are u64 | An 18.4 GB file with 300 million nodes and uses |
| Borrowed access | A store mounts borrowed bytes and reads borrow from it | The [mapped example](../examples/scale.rs) |
| History and provenance | Each commit records its edits. Each record keeps its origin | `verify_history` replays every commit |
| Deterministic reconstruction and compaction | Equal graphs give equal roots. Equal object sets give equal files | 160 random edit batches equal fresh builds |

## Identities

A **state** is the content of a graph. Two histories that reach the same graph have the same state. A **commit** is a publication of a state, with its parents and recorded changes. The commits still differ.

> Equal current outputs never imply equivalent future computation.

An equal state is therefore not permission to reuse a result, and neither is an equal output. Retain the commit pin with every reference. A consumer decides what else makes a result valid.

## Layout

[The byte specification](ordered2-format.md) has every detail. This is an overview.

All numbers are little endian. Digests are SHA-256 over the complete object. Every object starts with `KTR2`, a kind byte and three detail bytes, which are zero except in chunks.

| Kind | Contents after the eight-byte header |
|---|---|
| `T` chunk | u32 entry count, four column widths, one u64 base per key word, columns, values. Detail bytes are the map tag, the level and the encoding, now 1 |
| `S` state | Four root digests in the order below |
| `C` commit | u64 parent count, parent digests, state digest, changes digest |
| `X` edits | u64 count, then the edits in the order requested |
| `I` import | A digest that names the source of a graph that was loaded whole |

| Map | Key words | Value | Role |
|---|---|---|---|
| `N` | occurrence | Declaration | Authoritative |
| `F` | owner, slot | Edge ID, target, weight bits, u32 port, declaration | Authoritative |
| `R` | target, owner, edge | Empty | Derived |
| `E` | edge | Owner | Derived |

A declaration holds a u64 origin, a label and properties in ascending name order. Names carry a u8 length and are ASCII identifiers of up to 255 bytes: a letter or an underscore, then letters, digits and underscores. Property types are boolean, i64, u64, finite binary64, text, bytes and an external resource named by digest and length. A declaration is at most 64 KiB. Put larger payloads in external resources. The graph does not hold or check them.

**Chunks.** A chunk ends after a key whose mixed hash has five zero low bits, or at 128 entries. The average is 32 entries. Boundaries depend on keys alone, so changing a value never moves one, and a node with many uses spreads over several chunks. Each parent entry holds a child's last key, digest and leaf count.

**Columns.** There are three key columns and one for where each value ends. A key column stores each number as its distance from a base, in the fewest whole bytes that hold the largest distance. The value ends are plain offsets of the same kind. A width of zero stores nothing per entry: every key word equals the base, or every value has the same length. Unused key columns have width zero.

**Segments.** A segment starts with `KTSEG003`, an object count, the total length and a zero word. A directory of digest, offset and length follows in digest order. Bodies are padded to eight bytes and can be in any order. Compaction writes upper levels first and then leaves in key order, so nearby rows share pages. The segment pin is the digest of everything before the first body.

## Checks

| Operation | Establishes | Does not establish |
|---|---|---|
| Attach with `Verify::Now` | Every object matches its digest | That the graph is complete |
| Attach with `Verify::OnRead` | The directory matches the pin. Each body is hashed on every read | Anything about bodies not read |
| `Store::mount` | The header is sound. Each object is hashed on first use | That the directory is complete. A damaged one can hide an object but never substitute another |
| `Graph::open` | The commit and state decode | That indexes and references are complete |
| `audit` | A complete rebuild gives the same state | That the history is honest |
| `verify_history` | Every ancestor audits and its edits reproduce its state | Who published it |

Obtain commit and segment pins from a trusted place. A commit that `load` made names its source. Replay cannot check it without that source.

A check holds for the bytes as they were when it ran. Damage that comes later shows only when they are checked again.

## Edits, branches and merges

A batch of edits is judged by its final state. Every target must exist, and an edge ID cannot move to another owner. A refused batch prepares nothing.

**A whole graph comes in with `load`.** It builds a first commit from every occurrence with its complete row, in ascending order of ID, and refuses a graph that is not complete or not in order. Rows are encoded as they arrive, so the graph can be far larger than a batch of edits. The caller gives a digest that names the source, and the commit records it.

Preparing a commit publishes nothing. The reference repository stores the new segment and moves a branch in one SQLite transaction, only if the branch still points at the commit's first parent. A store in memory can hold more than was published, such as a trial. Whatever a commit shares with that is stored with it, so a published branch never rests on something that only one process had. A merge is refused unless all its parents are published.

**Not measured yet:** what was published while a compaction wrote its pack is read and written again under the lock for writing. A compaction also checks the whole database under it, without the packs: 72 to 225 ms at 105 MB, and 0.65 to 2.3 s at 1 GB. A merge and `branch_at` read every commit of the history under it. For very many megabytes or commits others wait that long.

`branch` starts a branch at the tip of another one, and `branch_at` at any commit that was published, which is how a changed past goes on beside the one that was. The repository itself is asked whether it has a commit, so a store that is older than a compaction will do. Starting such a branch and publishing a merge read every commit behind them, to count them.

A merge combines changes by occurrence and by complete ordered row. Two different changes to one row conflict, because the order of its uses matters. A history with several latest common ancestors is refused. **A clean merge is a valid graph, not a valid computation.** The consumer must requalify it.

`revert` takes back one commit and keeps what came later, under the same rules for conflicts. The result is a new commit, and the history keeps the one that was taken back. A merge commit is taken back towards its first parent.

### A conflict that is none

If the store cannot find an object of a commit, `merge` and `revert` are refused as `Error::Incomplete`. That says nothing about the graphs, so it is no conflict. `Conflict::Combined(Error::Missing)` is a real one: one side removed an occurrence that the other began to use. **v0.9.0 did not tell the two apart** and named a conflict in both cases.

The ordinary way there needs two processes that have the same evolution open:

1. One corrects the past, saves, compacts and removes the old packs. The commits that it replaced are dropped, because no branch or session names them any more.
2. The other still has their pins and merges two of them, or takes one back.

Load the repository again, take the commits from the branches or from the evolution opened again, and repeat the call. If a commit is then refused as `Error::Missing`, it is no longer in the repository. If `Incomplete` stays, run `knotrail audit`: the file may be damaged, or lack [commits that v0.9.0 left out](compute.md#commits-that-v090-left-out).

**If v0.9.0 named such a conflict and somebody resolved it by hand,** compare that commit with a merge by this version. With v0.9.0, 415 of 860 merges and 112 of 860 calls of `revert` on commits that had been replaced gave a false conflict, in 60 random histories.

A repository can also keep notes, such as why a commit was accepted. They are published together with a commit or on their own, belong to no graph and stay through compaction and backup. Kinds that begin with `knotrail.` are kept for the engine and refused from anybody else. [Replacing part of a graph](substitution.md) uses them for its receipts.

## What reaches what

`ordered2::analysis` answers three questions about one version of a graph.

| Function | Answer | Order |
|---|---|---|
| `reach` | All that some occurrences depend on, or all that depends on them, themselves included | The nearest first |
| `path` | The fewest uses through which one depends on another | From the reader on. Of several, the one with the lower slot where they part |
| `order` | Every occurrence after all that it reads, or one cycle by name | Of those that could come next, the lowest ID |

The graph does not know which uses are delayed, so the caller says which ones count:

```rust
use knotrail::ordered2::analysis::{order, path, Unordered};
use knotrail::ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A total reads a price. The price reads its own last value.
    let (price, total) = (1, 2);
    let read = |id, label| -> Result<_, knotrail::Error> {
        let body = Body::new(label, 1, &[])?;
        Ok(EdgeDecl { id, target: price, port: 0, weight: 1.0, body })
    };
    let edits = [
        Edit::PutNode(price, Body::new("Input", 1, &[])?),
        Edit::PutNode(total, Body::new("Sum", 1, &[])?),
        Edit::SetRow(price, vec![read(10, "YESTERDAY")?]),
        Edit::SetRow(total, vec![read(20, "NEEDS")?]),
    ];
    let mut store = Store::new();
    let tip = commit(&store, &[], &edits)?.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;

    // At most 100 uses may be read.
    assert_eq!(order(&graph, |edge| edge.record.label == "NEEDS", 100)?, [price, total]);
    assert_eq!(order(&graph, |_| true, 100), Err(Unordered::Cycle(vec![price])));
    let why = path(&graph, total, price, |_| true, 100)?.ok_or("no way")?;
    assert_eq!((why.len(), why[0].id), (1, 20));
    Ok(())
}
```

A use that does not count is still read and charged for. The first use beyond the limit is refused with `Limit`. The limit does not bound the occurrences, and `order` lists them all. Towards the readers each use is read twice, so allow twice as many.

One million nodes with two million uses in memory, on the same shared Mac with a load above 50. Middle of three runs, printed by `cargo test --release --features ordered2 --test analysis -- --ignored --nocapture costs`:

| Question | Time |
|---|---:|
| `order` of the whole graph | 1.3 s |
| `reach` to all 1,000,000 readers of the first node | 4.8 s |
| `reach` to the 1,856 inputs of the last node | 1.5 ms |
| `path` of 8 uses | 0.5 ms |
| A refusal after 1,000 uses | 0.8 ms |

A search costs what it reads. Only `order` always reads the whole graph.

The CLI uses `order` to refuse a plan that could wait for itself, and the other two for [`live reach` and `live why`](cli.md#ask-what-depends-on-what). Strongly connected components are left out, because nothing here needs them.

## Repository, packs and recovery

The repository needs the `sqlite` feature. These are the calls, in order:

```rust,ignore
let mut repository = Repository::create(path, Durability::Device)?; // later: Repository::open
let mut store = repository.load(Verify::Now)?;                      // a copy in memory
let tip = repository.head("main")?;                                 // None in a new one

let next = commit(&store, tip.as_slice(), &edits)?;                 // prepared, not kept yet
repository.publish("main", &next, &[])?;                            // on disk, the branch moved
let tip = next.admit(&mut store)?;                                  // now the store has it too
let graph = Graph::open(&store, tip)?;
```

- **Publishing does not change the store in memory.** Without `admit`, `Graph::open` answers that something is missing.
- **An open graph borrows the store.** Drop it before you admit the next commit, and open it again afterwards.
- **`open` never creates a file.** A mistyped path is an error. Any other file is refused and keeps its content, and `create` refuses a file that holds something.
- **`look` reads and leaves no trace.** It creates no file, not even the two that SQLite puts beside an open database. See [only look](#only-look).
- `publish_packed` writes a large segment, such as a first import, to a file of its own.

Small revisions go into SQLite. Compaction writes everything reachable from the branches into one pack file beside the database. The database file does not shrink then. SQLite uses its space again. SQLite alone decides which packs count, so an unfinished or unnamed file is harmless.

**Segments in the database are kept in levels.** The sixteenth of one level joins all of them into one of the next, in the transaction that adds it. So there are at most 15 of each level, and each object is written once for each level. Damage in one of them refuses the publication that would join it, as `Error::Damaged`, and every later one until it is repaired. A compaction from a store that still has everything does that, since SQLite itself reads the file correctly there. What SQLite finds damaged, such as rows out of order, an index that lacks a row or a page in the wrong tree, no compaction repairs. It checks the whole database before it drops anything, is refused as `Failure::File`, and leaves no pack behind. The way out is a backup from before the damage. One made now copies the damage or hides it. Without one, [`Repository::recover`](ordered2-format.md#if-one-of-these-tables-is-damaged) helps if only the order of rows or an index is wrong. **That includes an index that lacks a row,** for example the name of a session or a note. The row can still be read, but compactions are refused. The new repository has the index made again from its table, and can be compacted. A segment of more than 16 MiB becomes a pack.

**`load_mapped`, and `load` with `Verify::OnRead`, read one row for each segment.** An object is read when somebody asks for it, is checked then, and stays in memory with the store. So do the parts of the directories that were searched, 48 bytes for each object at most, unless `Store::hold_at_most` sets a limit. The store keeps the database open and reads what the repository holds at that moment. What a compaction dropped is missing then, also for a store that was loaded before. If a file cannot be read, the answer is `Error::Unread` and not that something is missing. Before anything counts as missing, the directory of every segment and pack is compared with its pin, once. If one is damaged, the answer is `Error::Damaged`. So the first object that is missing costs time for each pack and open store: for 100 MB in the system's cache 3 ms with objects of 4,000 bytes, 37 to 51 ms with 440 bytes and 111 to 138 ms with 56 bytes, and microseconds after that. A publication compares again before it refuses something as missing. `Verify::Now` still reads everything, and so does every load inside `look`.

| `Durability` | A published revision survives |
|---|---|
| `System` | A stopped process. On macOS a power loss can still discard the newest ones, back to when SQLite last moved its log to the database |
| `Device` | Also a request for the device to empty its cache. Slower on macOS |

**Take `Device` for checkpoints that have to last, and if your program saved its sessions in an `Archive`,** which always flushed like that. A session is saved as durably as its repository. Surviving a killed process and surviving a loss of power are two things: the first is tested on real processes, the second [only in a simulation](#a-simulated-loss-of-power).

The database uses a write-ahead log. Do not copy its file alone: use `backup`, then reload the copy with `Verify::Now` and compare its heads with pins kept elsewhere.

- **A backup gets its name last.** One that was stopped is not there under its name, and the same call makes it again. What it leaves begins with the name of the backup and ends in `.pack`, `.partial` or `.partial-journal`. Delete these files while no database of that name exists. A later backup has another random number and does not list them as its own. A name that is taken is refused, a finished backup included. **If two want one name at the same moment, one gets it and the other gets an error,** whether they make a backup or a new repository. That needs a file system with hard links. FAT and exFAT have none, so a backup there fails. Make it on another disk, close it and copy all its files.
- **Rows that lie out of order are put in order only in a new file.** `Repository::recover` reads the damaged one, makes the new one, reads its lists, objects, commits and saved sessions back and says what was moved. Results of sessions are left out and computed again. The new one keeps [a note](ordered2-format.md#a-recovered-repository) of it. See [which damage that is for](ordered2-format.md#if-one-of-these-tables-is-damaged). There is no command for it.
- **`backup` refuses an original whose evidence may be damaged, and writes nothing.** SQLite copies a damaged page without a word. If the page has lost count of its rows, the copy lacks them, and nothing in the copy shows it. In v0.9.0 such a backup was said to be done. So the lists are compared with what they have to hold, and SQLite checks the whole original just before it is copied. Damage in branches, notes, segments, sessions, logs, ticks or checkpoints is `Failure::File` or `Failure::Damaged`. So is a page that is used twice, an index with entries whose row is gone, and all that cannot be given to one table. To keep such a file, close it everywhere and copy the file itself with its log and its packs. Then [see what helps](#what-is-guaranteed-about-damage). **Damage that SQLite does not see goes into the copy:** an older page of a log, of ticks or of checkpoints without a trace in another page, and changed bytes in a pack, of which only the length is compared. `knotrail audit` finds that in the original as in the copy, and loading with `Verify::Now` finds it in a pack. An older page of `knotrail_doubt`, the table of refutations, is not named by either. [What it costs](#what-a-backup-costs).
- **Damage in saved results alone takes no backup away,** since they can be computed again. The copy has those that can be read, or none if SQLite cannot read them all. Sessions take only results that are whole, and compute the rest. This needs a program with the feature `compute`: without it nobody can check the logs beside such damage, and a repository with sessions is refused. An index that is damaged is made again in the copy, if every entry in it can be read and has its row. An entry without one looks the same as a lost row, so then the backup is refused. If the table was changed and not the index, the copy has the same damage, and `check_file` finds it there too.
- **A write fails if a file of the database is gone,** because somebody removed, renamed or replaced the database, its log (`-wal`) or the index of the log (`-shm`). Nobody would find what was written. The same holds for saving a session. Open it again before you go on. A database that somebody **overwrites in place**, for example with `cp`, stays the same file, so that is not noticed. **Never copy over a database that a process has open.** What is confirmed after that can be lost, and the file may not open again. In trials that also left the old `-shm` there and emptied or replaced the `-wal`, this happened in 4 of 96 ways, in v0.9.0 as well.
- **To put a backup in place of a repository,** close every process that has it open. Move the old database into another directory together with its `-wal`, its `-shm` and its packs, under the names that they have, and keep all of it: the newest commits can be only in the `-wal`. Then open the backup and call `backup` with the name that is free now, and audit the result. Do not rename a repository by hand: the names of its packs begin with the name of the database, so opening it says that a pack is not found. The backup itself stays as it was.
- **If the volume goes away while the repository is open, the system may end the process with signal 10 (SIGBUS)** instead of a refusal, because SQLite maps the file `-shm` beside the database. Open the repository again once the volume is back, and run `knotrail audit`. With v0.9.0 on macOS, disk images on APFS and HFS+ were detached by force in 228 rounds during commits, saves, compactions and backups. Every acknowledged commit and save was there, and every audit passed. A forced detach is not a drive that is pulled out or loses power, so this shows nothing about those.
- **A repository is one, whatever path leads to it.** Links are followed when it is opened, and packs lie beside the database, also after a change of directory. Their names carry a random number of this copy, and `unreferenced` lists only those.
- **A repository says what it is.** One of an older format, of a later one, one that was never finished and one with an unknown feature are each refused by name. That is known before the file is opened for writing, so neither it nor its log changes. The exception is a file that another process puts in its place at that very moment: its log can then be moved into it, which loses nothing.
- **A branch, a note or a session that is lost is not taken for one that never was.** The repository knows [how many there have to be and their sum](ordered2-format.md#the-seal). If a list was changed, everything that asks for it is refused as `Failure::Damaged`, and nothing is copied. The commits are whole all the same: load, and open one by a pin that you kept elsewhere. Asking for one branch reads the list of all: 8 ms with 10,000 branches and 0.1 ms with 100, on an M3 Max with other work. Whoever asks often calls `branches` once.
- **Packs without their database are not an empty repository.** `create` refuses that name and `open` says that the database is lost. Put a backup of it back. The packs alone do not tell where the branches were. In a directory that may not be listed nobody can see the packs, so there is no such warning.

The library has no unsafe code and does not create mappings. The caller supplies one and must keep its bytes unchanged.

### Only look

```rust,ignore
let (tip, store) = Repository::look(path, |repository| {
    Ok((repository.head("main")?, repository.load(Verify::Now)?))
})?;
```

- **Everything read in the closure is of one moment,** whatever another process publishes meanwhile. If the repository has no log at that moment, it waits until the next write must give the file another time. That takes up to two seconds after the last write if the file has a time in whole seconds, as on FAT or after `tar` or `rsync` restored it, and at most 20 milliseconds otherwise. Beside a writer it can take that long more than once. On FAT and exFAT somebody who sets the time of the file back can still hide a write.
- **The repository exists only inside the closure,** and nothing there can write to it or back it up. Pins and a loaded store may leave it. For what was published later, look again.
- **If another process spoiled the read, the closure runs again,** so let it do nothing but read. After about twenty times this gives up with `ResourceBusy`.
- **No other thread of the same process may open the repository for writing meanwhile.** SQLite has one index of its log for each file and process. If looking came first, that index is only for reading, and the writer is refused until it is opened again. A repository that was open before is not disturbed.
- **A stopped process can leave files that only a writer can put in order:** a log without its index, or a journal to undo. `look` refuses them as `Interrupted` after about a tenth of a second. Open the repository once with `Repository::open`, or with `create` if it was stopped while creating.

### What is guaranteed about damage

| State of the file | What holds |
|---|---|
| **Healthy** | Acknowledged writes are kept, under the [model of failure](#what-faults-do) that this page documents |
| **Logical damage:** SQLite reads the file, but a row is changed, lost or in the wrong place | It never influences a result in silence. It costs time, or it is refused by name |
| **Physical damage that was noticed:** the structure of the database is broken, for example two trees name one page | Recovery and maintenance never make it worse. The write that met it is refused and changes nothing, as `Failure::File` if the check of the whole file found it. One exception: if a save finds that only saved results are damaged, it drops them, and they are found by cause or computed again |
| **Physical damage that nobody noticed** | **Outside the guarantee of v0.9.** An ordinary save or publication on such a file can lose data, also data that was acknowledged before. Checking the whole file before each write would cost too much |

An older state of the whole file, or a log without its end, is not damage that the file itself can show. Only a pin that is kept elsewhere reveals it.

**After a refusal as `Failure::File`, no process should write to the file.** The repository that met the damage refuses every write until it is opened again. The same holds if a save was refused by another name, such as a damaged entry, and SQLite then finds the file itself broken. Another process, or one that opens it anew, does not know of it. Stop them all, and copy the file with its log and its packs. Then take the last good backup. Without one, [`Repository::recover`](ordered2-format.md#if-one-of-these-tables-is-damaged) makes a new repository if only the order of rows, an index or saved results are wrong, and leaves the original as it is. `knotrail audit` says [what else can be done](cli.md#what-a-commit-proves). `backup` refuses such a file, unless only results or an index are damaged.

**Audit and back up before long training, and after copying or restoring a repository.** Audit the repository itself first, then make the backup with `Repository::backup`, and audit that too:

```sh
knotrail audit graph.db 1000000    # refuses if there are more commits than this
```

**An audit of the backup alone is not enough.** A backup writes the rows to pages of its own. If two tables of the original share a page, each gets a copy of it, and SQLite finds nothing wrong in the backup any more. `backup` asks it about the original first, but v0.9.0 did not. The audit replays every change, checks every saved session, and lets SQLite check the whole file. It writes nothing. In a program, `check_heads`, `check_sessions` and `Repository::check_file` do the same. **Keep every backup until the next one has passed.** Compare its heads with pins kept elsewhere.

### What a backup costs

SQLite reads the whole original once before it is copied. That takes the longer the more rows there are, since each is looked up in every index. Measured on a laptop that had much else to do, with warm files, in release builds:

| Original | Check alone | Backup without the check | Backup with it | Rounds |
|---|---|---|---|---|
| 110 MB, rows of 200 bytes | 1.5 to 3.0 s | 4.4 to 9.0 s | 8.4 to 9.8 s | 5 |
| 995 MB, rows of 200 bytes | 54 to 56 s | 35 s | 69 s | 1 |
| 107 MB, rows of 20,000 bytes | 0.05 to 0.17 s | 2.7 to 3.9 s | 2.2 to 7.7 s | 5 |
| 1,027 MB, rows of 20,000 bytes | 0.7 to 1.1 s | 5.4 to 5.5 s | 7.0 to 7.8 s | 2 |

So a large file of many small rows takes about twice as long. The original is read in one transaction meanwhile, and others can go on writing. If something is found, each table is checked once more by itself.

### What faults do

The tests cause each fault and then read every branch and all of its history again. No commit that was reported as done was lost, except where the table says that heads go back.

| Fault | Outcome |
|---|---|
| The process is killed before any system call that changes a file, or halfway through a write | The old or the new state, complete. Tried at every call of publishing both ways, compaction, backup and saving a session, on macOS |
| Any of these calls fails, once or from then on | An error, or the work is done. Trying again works, with the same repository or a new one |
| A sync fails and goes on failing | An error, **but the commit, or the backup, can be there after reopening**. Look before trying again |
| Only the full flush of the device fails, and an ordinary sync works | A pack that is being written: an error. The database: SQLite makes the ordinary sync and **reports nothing** |
| A full disk, or a file that may not grow | An error. Everything published stays, and trying again with room works |
| A pack that is cut, changed, missing or unreadable | Refused, also by `compact`, which then drops nothing. Another length is noticed when the repository is opened. Only `Verify::Now` looks at the zeros between objects, which hold no data |
| A changed byte in the database | **Reading** is refused, or gives the same branches and commits. SQLite has no digests, so [the repository keeps sums](ordered2-format.md#the-seal). A write that does not find its row is refused too, and never said to be saved. **Writing** to a file whose structure is damaged can lose data if nobody has noticed the damage. See [what is guaranteed](#what-is-guaranteed-about-damage) |
| A log that is cut or changed | An earlier state, complete, **without an error** |
| An old log beside a newer database | The old heads, **without an error** |
| The database, its log or the index of the log is removed, renamed or replaced while it is open | Every write is an error, also one that is on its way. What was written since is lost, and what was only in the log too |
| The database is lost and its packs are there | An error, both to open it and to create a new one |
| Several threads or processes publish and compact at once | Nothing that was reported as done is lost |
| Two backups to one new name at once, or a backup and a new repository | One gets the name. The other gets an error |
| A lock held by another process | An error after five seconds. Readers go on |
| Files opened while they were read-only | SQLite can leave a log and an index that are read-only too. Make those writable as well |

Only pins kept elsewhere reveal the cases without an error. In [random histories](../tests/storage_histories.rs) of commits, branches, merges, reverts, compactions, backups and restores, every state was read again after each step and equalled a plain model. The Python reader read the same repositories, whole and damaged, and [gave the same answer](ordered2-format.md#a-second-reader) each time. Two processes published to one branch while a third compacted, and no reported publication was lost.

**Not shown.** Killing a process says nothing about a loss of power, which is [only simulated](#a-simulated-loss-of-power). The faults at every system call run only on macOS with Apple silicon. Network file systems, two machines on one volume, disks that return wrong data without an error, and Windows were not tried.

### On Windows

**Windows is not supported yet.** Nothing on this page is promised there. This is what [eight tests](../tests/windows.rs) and one trial by a consumer showed on Windows Server 2022, on 30 December 2026 with the engine of v0.10.2. Seven of the eight fail:

| On Windows | What happens |
|---|---|
| `Repository::publish` of a small commit | Works, and the repository can be read again. By reading, it fails when it has to write a pack, which it does above 16 MiB |
| `publish_packed`, `compact`, `backup`, `restore` and `recover` | Fail with "Access is denied", because the folder is opened as a file to sync it. What they leave behind was not looked at |
| `Repository::look` at a repository that was closed | Reads it correctly, also one that Linux wrote. It leaves `-wal` and `-shm` files beside it, so **reading only does leave a trace there** |
| `Repository::look` while a writer has commits in the log | Fails with "invalid uri authority" |
| `Repository::look` after a writer was stopped, or in a folder that cannot be written | Not tried. Expect an error |
| A file that is replaced while it is open | Not noticed, by reading. Only a missing one is |
| A loss of power | Nothing is known, whatever the `Durability` |

If you only read there, take a complete copy with its packs, made after the writer had closed it, in a folder that can be written. [Issue 163](https://github.com/chrishayuk/knotrail/issues/163) says what is missing. Those tests have to pass on Windows first.

More seeds, steps, rounds and changed bytes, on Linux and macOS:

```sh
KNOTRAIL_LONG=1 cargo test --release --all-features --test repository_faults --test storage_steps --test storage_faults --test storage_histories --test storage_processes
```

### A simulated loss of power

**No power was cut, and nothing here was tried on a real device.** A [test](../tests/power_loss.rs) does some work, writes down every write, new length, sync, rename, link and removal, and works out what a disk may hold if the power fails after any of them. What was synced is there. Of the rest any part may be, in any order, also a part of a write in sectors of 512 bytes. A name can be missing although the file was synced, as long as its directory was not. After renaming, both names can be there. Where a file grew there can be zeros, or what a removed file of the same name held, such as an older log. The test opens each of these states and verifies all of its history.

Two devices are simulated. One keeps whatever was synced. The other has a cache that only `F_FULLFSYNC` empties, as Apple describes for macOS. Linux empties it with every sync, so there both are the same.

| Work | A device that keeps what was synced | A device with a cache |
|---|---|---|
| `Durability::Device`: create, `publish`, `publish_packed`, `compact`, `backup` | The state before or after, and nothing acknowledged is lost | The same |
| `Sessions::save` and `save_evolution`, with `Durability::Device` | The same | The same |
| `Durability::System` | The same | **The newest acknowledged steps can be lost.** What is left is an earlier state, complete and without an error |

**What `System` can lose on macOS** is what was published since the repository was created, opened or compacted, or since SQLite last moved the log to the database, which it does by itself after about a thousand pages and when the last connection closes. Nothing older. **There is no error**, so only a pin that is kept elsewhere shows it.

**A compaction can never go back** once `compact` has returned, at any durability, so that you may delete the old packs then.

**How many states were opened.** One run of all but the last test, with 2 threads on an M3 Max on 27 December 2026, at commit `03d80ab`. The states of both devices are added up. Every third one was also worked on until all steps were done. The two rows about sessions are from a run of their two tests alone, on 28 December 2026 at commit `07f92fc`. The other tests did not run again then.

| Work | Calls written down | States |
|---|---:|---:|
| `publish`, `Device` | 32 | 2,326 |
| `publish_packed`, `Device` | 34 | 1,944 |
| `compact`, `Device` | 36 | 2,010 |
| `backup` of a `Device` repository | 60 | 1,792 |
| `backup` of a `System` repository, run one commit later | 60 | 1,876 |
| Create a repository and publish, `Device` | 59 | 1,815 |
| All of these after each other, `Device` | 190 | 7,273 |
| `publish`, `compact` and all after each other, `System` | 32, 36 and 190 | 9,838 |
| `Sessions::save`, in an old and in a new repository | 53 and 145 | 19,628 |
| `save_evolution`, in an old and in a new repository | 59 and 159 | 22,058 |

With `System` and the cache, 2,196 of 7,670 states had lost acknowledged steps, at most three. All of them were complete. **The calls of macOS are covered only by such a run on a Mac with Apple silicon.** The same tests run on Linux with the calls that are made there. **They are run by hand** and not at every change, since 27 December 2026: after a change to what is written or synced, and in full [before 1.0](releasing.md#the-simulated-loss-of-power). That page says when they last ran.

**The tests notice a missing sync.** They always run again without the syncs of files, without those of the directory, and with ordinary ones only. By hand, nine faults were planted in the engine, one at a time. Eight were noticed: a pack without a sync of its bytes or of its name, a row before its pack, `synchronous` at `OFF` and at `NORMAL`, no full flush for `Device` or for the file of sessions that the engine had then, and a journal of ordered1, which it had then too, without its last sync. The ninth was a backup that does not sync its database before the hard link. It changed nothing, because SQLite has synced that file already.

**Not checked:** a second loss of power while the first one is repaired, a device that says that its cache is empty when it is not, sectors that are torn or hold something that nobody wrote, damage to what was safe, bytes of a removed file with another name, several writers at once, and a full disk at the same time. Of more than six things that were not safe, only some combinations are tried, always with everything up to one moment and nothing after it. The [file with the model](../tests/stored/power.rs) lists the rest.

All of them:

```sh
cargo test --release --locked --all-features --test power_loss -- --ignored --skip the_same_with_many_more_states
```

Many more states, which takes much longer:

```sh
cargo test --release --all-features --test power_loss -- --ignored --nocapture the_same_with_many_more_states
```

## Carry a history over

[`knotrail-convert`](cli.md#files-of-earlier-versions) turns the revisions of an ordered1 journal into commits, oldest first, and one snapshot into one commit. The first is stored whole and each later one as only what it changed. The old file is only read:

```sh
knotrail-convert grid.journal grid.db
```

The converter reads the old file with knotrail 0.8.0, the version that wrote it. That version makes each commit and turns it back into a snapshot, and the converter stops unless the bytes are the same. The engine of this tree then makes the commit again, and the conversion is refused unless it is the same commit. It lists the commit for each root, since anything that referred to a root must refer to the commit instead. The repository keeps this too, one note for each commit. `Repository::notes("converted.ordered1")` gives them in order, each as the 32 bytes of the old root and then the 32 bytes of the commit. Keep the old file until nothing needs it. Measured for v0.5.2, when the engine carried histories over itself: 200 revisions of a graph with 10,000 nodes and 30,000 uses, each with one changed connection, went from 521 MB to 5.9 MB in 6 seconds.

**Uses get IDs, which ordered1 does not have.** In a row that changed, the uses before the first difference and after the last one keep theirs. Those in between keep theirs if there are as many as before. Otherwise they get new ones. So of two equal connections it cannot say which one was removed. Whoever knows should publish that change as an ordered2 edit.
## Measurements

```sh
cargo run --release --locked --all-features --example scale -- synthetic 1000000
cargo run --release --locked --all-features --example scale -- git path/to/repository
```

The [example](../examples/scale.rs) maps a packed graph, reads it cold and warm, then publishes 1,000 one-edge revisions at each durability. The synthetic graph gives each node two uses with scattered targets. The real one holds the commits, trees and blobs of git's own repository. It has 60.7 million uses, each with a file name.

Measured with Rust 1.98 on a shared macOS arm64 machine with 128 GiB of memory. One million nodes is the median of three runs. The other two are single runs. The 100M run shared the machine with builds. Times are milliseconds.

| | 1M nodes | 100M nodes | git, 427,041 nodes |
|---|---:|---:|---:|
| Uses | 2,000,000 | 200,000,000 | 60,728,186 |
| Pack bytes | 180,033,640 | 18,403,380,304 | 6,984,991,040 |
| Open the mapped pack, cold | 1.1 | 25.7 | 2.5 |
| One row, cold, median | 0.32 | 20.6 | 1.3 |
| One row, cold, 99th percentile | 1.0 | 48.0 | 8.2 |
| **One-edge revision, `System`, median** | **0.12** | **0.18** | **0.80** |
| One-edge revision, `System`, 99th percentile | 0.23 | 0.31 | 6.1 |
| **One-edge revision, `Device`, median** | **4.6** | **4.5** | **5.4** |
| One-edge revision, `Device`, 99th percentile | 9.5 | 8.8 | 14.0 |
| Bytes added per revision | 11,384 | 13,963 | 16,125 |
| Reopen after 2,000 revisions | 16 | 19 | 22 |
| Audit | 557 | 77,648 | 23,729 |
| Compact | 385 | 45,602 | 12,290 |

A revision covers editing and publishing. It does not follow graph size. A whole ordered1 revision of one million nodes took about 1,030 ms when it was [measured before v0.2.0](performance.md#cost-of-admission-hashing).

**One change in a long row.** An edit of a use reads the whole row and compares it. Only what changed, or has another place now, is then looked up and written. An edit that moves the uses after it, such as an insertion at the front, still writes all of those. The [example](../examples/long_row.rs) replaces the first, middle and last use:

```sh
cargo run --release --locked --features ordered2 --example long_row -- 1000000
```

| Uses in the row | v0.10.2, microseconds an edit | Now |
|---|---:|---:|
| 1 | 6.1 to 20.7 | 3.8 to 5.3 |
| 8 | 29.7 to 100 | 13.5 to 23.8 |
| 64 | 306 to 866 | 62 to 141 |
| 1,000,000 | 2,710,000 to 9,170,000 | 245,000 to 449,000 |

The least and the most of two runs on a busy machine, each the median of five rounds. The short rows were changed 2,000 to a commit. Identities and refusals are the same for every graph that passes `audit`.

**An edit does not check the uses that it leaves alone.** Up to v0.10.3 it looked each of them up in the indexes, so an edit could come upon damage there, or write a missing index entry again. Now `audit`, or a read of that entry, finds it. A store that was loaded with `Verify::OnRead` can therefore accept an edit beside a damaged part of an index.

The next table is a record. It compares ordered2 with ordered1, which the engine had up to v0.8.0, in memory with the same content. The example no longer measures ordered1. A walk visits a node's uses and their uses.

| | ordered1 | ordered2 | Difference |
|---|---:|---:|---:|
| 1M synthetic, bytes | 196,000,076 | 176,133,600 | 10% smaller |
| 1M synthetic, 100,000 walks | 129 | 147 | 14% slower |
| git, bytes | 3,915,642,768 | 4,150,055,048 | 6% larger |
| git, 100,000 walks | 2,076 | 3,697 | **1.8 times slower** |

The synthetic walks are the middle of three runs with version 0.5.3, the last of three rounds each. The git figures are from version 0.5.1. On a smaller repository, QLM's own with 202,883 uses, version 0.5.3 walks 3% faster than that and is 1.7 times slower than ordered1.

Walk times are for repeated reads through `Graph::rows`. The first pass is slower because it checks and remembers each chunk it meets.

**Everything once.** `Graph::visit` goes through a range of identities in ascending order, each occurrence with its uses. It reads every chunk once, some leaves in one transaction, and keeps no object. The [example](../examples/visit.rs) compares it with `get` and `Rows::row` for each occurrence, on one million nodes and two million uses, a pack of 180 MB:

```sh
cargo run --release --locked --all-features --example visit -- 1000000
```

| Loaded with | Milliseconds, single and visit | Million instructions | Peak MB of the allocator |
|---|---:|---:|---:|
| `Verify::Now` | 835 and 255 | 8,375 and 2,475 | 261 and 261 |
| `load_mapped` | 1,040 and 204 | 9,975 and 2,267 | 13.7 and 0.1 |
| `Verify::OnRead` | 1,336 and 344 | 15,235 and 3,879 | 162 and 11.4 |
| `Verify::OnRead`, `hold_at_most` 32 MiB | 1,531 and 512 | 16,341 and 5,032 | 155 and 4.4 |

Medians of three runs, with loading, on a machine that was busy. What is mapped is not in the last column. Of the 11.4 MB nearly all are directories, which grow with the number of objects unless there is a limit.

Against the targets:

| Target | Result |
|---|---|
| Revision under 1 ms at 1M nodes | Met with `System`. Not met with a device flush, which takes about 4 ms by itself |
| Revision under 5 ms at 100M nodes | Met at the median. The 99th percentile with a device flush is 8.8 ms |
| Size under 20% above ordered1 | Met on both graphs |
| Walks under 25% slower | Met on the synthetic graph. **Not met on the git graph**, where most uses lead to files, which have empty rows |
| Exact historical reconstruction | Every state in the tests and in the [branch and merge example](../examples/branches.rs) |
| Recovery from interrupted publication | All process kills in two manual tests of 25 each, plus the interruption tests. Power loss is [only simulated](#a-simulated-loss-of-power) |

**A graph larger than memory.** The [example](../examples/outgrown.rs) ran in a Linux virtual machine with 4 GB of memory on the graph of 100 million nodes, a file of 18.4 GB. It opened in 2.3 ms. A million scattered rows were read and compared with what the graph was made from, at 0.17 ms each on average. The process kept 3 MB of its own and at most 3.3 GB with mapped pages, which the system can take back. The file was shared from the host, which may have had it in its own memory, so the times are not those of a disk. 

**Edits, walks and recovery beyond memory.** On 27 December 2026 the same program ran on 40 million nodes with 80 million uses, a file of 7.4 GB, in a Linux container that may use 2 GB, file pages included. The file lay on the disk of the virtual machine. The container ran in Docker on a Mac with `--memory 2g --memory-swap 2g`. Its `memory.events` counted 1.6 million times that the kernel had to make room, and none of the steps in the table was stopped for memory. These are single runs by hand. Their output was not kept and nobody else has repeated them. The example reads its memory from `/proc`, so outside Linux it prints zeros there.

| | Time | Memory |
|---|---:|---|
| Open | 41 ms | 1 MB of its own |
| A row after opening, median and slowest of 100 | 1.5 and 35.5 ms | |
| A million scattered rows, each compared | 0.33 ms each | 1 MB of its own |
| From a row to both its targets, a million times | 1.2 ms, then 0.33 ms | 357 MB of its own |
| 1,000 edits, each one commit | 12 ms, slowest of 100 32 ms | 17 MB of its own |
| Open again, with all 1,000 edits checked | 17 ms to open | |

Then an editing process was killed 25 times at random moments within the same 2 GB. **Each time the last reported commit was there,** or the one being published after it, with every edit up to it, 2,136 in the end. This compared the rows that were edited, not the whole graph. The host was busy and may have kept part of the virtual disk in its own memory, so on a bare disk these times would differ. **A full audit does not fit.** It needs 3.2 GB of its own for this file, 80 bytes for each node, and was stopped by the system within 2 GB. On the Mac, without that limit, it took 72 s and passed, in one run. The loop that killed the editor was not kept. The one below does the same.

At one million nodes, where the file fits into memory, the same was done on a Mac with full disk flushes, and the audit after the last of 3,717 edits passed. That run was by hand and kept nothing. It was repeated on 27 December 2026 at commit `c2f9782`, once, with this loop:

```sh
outgrown build FILE 1000000
last=$(outgrown edit FILE 1 | sed -n 's/^published [0-9]* //p')
for i in $(seq 1 25); do
  outgrown edit FILE 1000000 >PUBLISHED &
  sleep "$(awk "BEGIN{print (300 + $RANDOM % 2700) / 1000}")"
  kill -9 $!
  wait
  seen=$(sed -n 's/^published [0-9]* //p' PUBLISHED | tail -1)
  last=${seen:-$last}
  outgrown check FILE "$last"
done
outgrown audit FILE
```

All 25 checks passed. Each killed process had reported 15 to 244 commits. The audit of the whole graph after the last of 2,656 edits passed, in 0.84 s and with 129 MB at the peak, as `/usr/bin/time -l` counts the memory of the process.

Other costs:

- **Peak memory was 43 GB** while the 100M run built, audited and compacted its graph. Reading a mapped pack needs far less.
- **Cold rows at 100M nodes take about 20 ms.** Other builds were using the machine, so repeat this before relying on it.
- **An empty row costs two lookups.** The first finds no uses and the second tells an empty row from an unknown occurrence. ordered1 needed one. Uniformly long rows were not slower.
- **Edge names are stored on every use.** That is why the git pack is much larger than the same graph without them.

### Why 32 entries per chunk

The same code with other averages, and a maximum of four times the average. Middle of three runs, in memory, milliseconds. The real graph is the history of QLM's repository: 24,888 commits, directories and files with 202,883 uses.

| Average entries | 16 | **32** | 64 | 128 |
|---|---:|---:|---:|---:|
| Real, pack bytes | 25,977,608 | **23,280,152** | 22,045,456 | 21,543,280 |
| Real, 100,000 walks | 264 | **245** | 231 | 221 |
| Real, bytes added per revision | 8,221 | **10,587** | 17,957 | 30,899 |
| 1M synthetic, pack bytes | 210,642,104 | **180,033,640** | 165,267,992 | 159,387,752 |
| 1M synthetic, bytes added per revision | 7,582 | **11,384** | 17,871 | 31,699 |
| Change one connection in `compute`, 1M operations | 0.076 | **0.084** | 0.105 | 0.150 |

Going from 32 to 64 saves 5 to 8% of the size and about 6% of a walk, and writes 57 to 70% more for each revision. Graphs here are meant to change often, so 32 stays. The trained QLM graph below is too small to decide this, and larger ones may still.

## A trained QLM graph

The graph of a trained QLM block, 56 operations with 351 learned read weights, went through the whole list by hand on 26 December 2026. QLM's own code computed the results.

1. Five revisions in an ordered1 journal, each with another weight changed, became ordered2 commits. Each came back byte for byte.
2. Two branches changed different weights and were merged. One side was then taken back out.
3. The repository was compacted, closed, opened again and replayed.

At each of the nine commits, three ticks gave the same bits as before each step and as QLM's ordinary run. All edits changed results, and the merge computed neither of its two sides but both changes together. This is a small graph of operations. Larger graphs that QLM acquires while it works were not tried.

## Lessons carried over

These come from the QLM storage experiments (FORMAT-004 to FORMAT-020) and VINDEX3.

- Re-reading the full history on each append was the writer's bottleneck. Check new segments only, and keep a cold audit for damage to old ones.
- The best chunk size depends on the workload. Narrow chunks favour edits. Treat 32 as a starting point.
- Content identity is not publication identity. Equal siblings need an ancestry check.
- Reverse references are derived and never authoritative.
- Runs with equal outputs diverged on the next input. A cache key needs ordered dependencies, evidence, policy and revision. A failed run must leave no cache entry behind.
- On small graphs, reuse could cost more byte work than recomputing. Measure it.
- Refuse unknown content. Keep one authority for meaning, however many physical forms exist.

## Open questions

1. An edge ID must be unused in the parent state. Nothing checks that it was never used earlier in history, so publishers must not recycle IDs.
2. Inserting a use early in a row rewrites every later slot. Long rows may need order keys in place of positions.
3. Can one lookup tell an empty row from an unknown occurrence?
4. Can repeated strings, such as file names on edges, be stored once?
5. Can an audit or compaction of a very large graph use less memory?

## Before this can replace ordered1

ordered1 has left the engine. This list stays as the record of what ordered2 has to show, and its open points are still open.

- [x] An independent reader [reproduces a pinned history and its refusals](ordered2-format.md#a-second-reader).
- [x] A process killed while publishing or compacting recovers a complete history.
- [ ] Power loss tests pass on real devices. Only [a simulation](#a-simulated-loss-of-power) was tried.
- [x] A memory-mapped store opens and reads a large graph in place.
- [x] The same is shown on a graph [larger than memory](#measurements), and edits, walks and recovery too. Each was one run by hand. A full audit did not fit there, so after a kill the rows that were edited were compared.
- [ ] Chunk size is chosen from edit, walk and size measurements on real QLM graphs.
- [ ] Scattered walks meet a target agreed with consumers.
- [x] A QLM graph survives import, edits, merge, compaction and historical replay [with its behaviour checked](#a-trained-qlm-graph).
- [x] [Conversion from ordered1](#carry-a-history-over) is documented, and every revision comes back byte for byte before it is published.
