# Keep a graph in fewer bytes

**An experiment, behind the cargo feature `dense`.** Without it nothing changes, and no repository has this form unless you ask for it. The form on disk can change in the next version.

A graph of many small declarations says the same things again and again: the same labels, the same weight, identities that lie close together. The compact form keeps such things once. It is still a graph: every occurrence, use and property can be read and changed by itself, and **every commit, chunk and state has the identity that it had.**

```toml
knotrail = { version = "0.12", features = ["dense"] }
```

## Before you begin

- **Close other programs that have the repository open.** One without the feature that goes on reading says `Damaged` instead of the name of the feature. Nothing is damaged then.
- **Make a backup first, and keep it** until the form is no experiment any more.
- **A program without the feature cannot open the repository afterwards.** That goes for v0.10 and before, for the Workbench and for the command line tool as it is installed by default. Each refuses it by the name of the feature and changes nothing. `cargo install --locked knotrail-cli --features dense` gives a tool that can.
- **The way back is `Repository::compact`.** It writes the usual form with the same identities, as long as nothing is damaged. With an index left out, build that first.

## The calls

```rust,ignore
// A repository that is there already. The branches stay, and so do all commits they reach.
let store = repository.load(Verify::Now)?;
repository.compact_dense(&store, &[], 1_000_000)?;

// A new graph, written in this form while its rows arrive.
repository.sort_within(64 << 20);
repository.import_dense("main", source, rows, &[])?;
// Or use by use, if a row can be too long to hold, and with both indexes at once.
repository.import_dense_pieces("main", source, pieces, &Derived::ALL, &[])?;

// Leave an index out, and have it again.
repository.drop_index(Derived::Incoming)?;
repository.build_index(Derived::Incoming, 1_000_000)?;

// What is lost, if something is.
repository.damaged_blocks()?;
```

`unreferenced` lists the packs that a compaction replaced. Remove them once no process has the old ones open.

**Later commits** are published as always. They are kept as what differs from older chunks, and the next `compact_dense` takes them up. Their lists of edits leave out records that the graph has, before and after a compaction, if that makes a list shorter by a quarter at least. **v0.11.0 cannot open a repository with such a list.** It names the feature `lists` and changes nothing.

**Two indexes can be left out.** `Derived::Incoming` says who uses an occurrence, and `Derived::Owners` which row has a use. Both follow from the rows. Without them you can read occurrences and rows, visit everything, publish occurrences and check a history. What needs them is refused as `Error::Unindexed`: who uses what, a use by its identity, and every edit of uses. They are never built without being asked for. `import_dense` leaves both out.

## What it takes

One graph with about 40 million occurrences and 121 million uses, and one of an eighth of that. They belong to a program that uses the engine.

| | Smaller | Larger |
|---|---:|---:|
| Usual form, one pack | 1,964 MB | 15.4 GB |
| Compact, with both indexes | 688 MB | 5.36 GB |
| Compact, without them | 240 MB | 1.92 GB |

Graphs that keep their content in large byte values gain little: 1 to 6 percent for two others.

**These are the packs of v0.11.0.** A compaction now names occurrences by their place in a table of each pack, and the packs are smaller. A graph of 2 million occurrences with random identities, three uses each and two small properties took 176.5 MB and not 293.6 MB with both indexes, and 63.9 MB and not 108.0 MB without them. Such a repository can only be read by a version that knows the feature `places`. **Each pack that is read keeps its table in memory, outside the limit of `Store::hold_at_most`:** about 6.5 bytes for each occurrence, so about 390 MB for the three packs of a graph with 20 million occurrences.

**A change,** in bytes for each change, in the smaller graph with both indexes. The changes are scattered over the whole graph:

| Changed | In a commit | v0.10 | At once | After the next compaction |
|---|---:|---:|---:|---:|
| The weight of a use | 1 | 13,748 | 864 | 425 |
| | 100 | 8,627 | 274 | 119 |
| | 1,000 | 6,708 | 199 | 126 |
| The target of a use | 1 | 36,999 | 1,965 | 1,150 |
| | 100 | 22,079 | 882 | 560 |
| | 1,000 | 15,069 | 633 | 469 |

These are the bytes of segments and packs. The pages of SQLite add 2 to 6 percent to what is written at once.

**Memory of an import.** With `sort_within` at its 64 MiB and the graph given use by use, the process that wrote the smaller graph took at most 159 MB, and 408 MB for the larger one. In v0.11.0 that was 412 MB and 2.1 GB. Both are for a program that reads a stored graph piece by piece and passes it on, and include that. A program that builds its graph in memory first has that in memory too. About 40 bytes for each object of the new pack stay in memory, so this still grows with the graph. `import_dense` needs each row as a whole, and the larger graph has one with about 20 million uses, so give such a graph to `import_dense_pieces`. One run each, on a busy machine.

## What it costs

- **Reading takes more work** than in the usual form, because chunks are put together again. Every object is compared with its digest then, whatever the setting of `Verify`.
- **Damage takes more with it.** One damaged byte can take a block, which is about five chunks in such a graph, and up to 64 later versions of each. Between two compactions there is no such limit. Damage is always noticed before anything of it is used, and `damaged_blocks` names what is lost. With a chunk, the edits of the commit that made it can be lost too, since their list no longer has the records itself. [The format](dense-format.md#damage) has the details. A damaged pack can also stop later commits, which are refused then. Nothing repairs a pack, so keep backups.
- **An index that was left out takes time to build,** since every use has to be read and sorted. An import has sorted them already: with 15 million uses both indexes took 2.5 seconds more there, and 15 afterwards. So name them in `import_dense_pieces` if the graph is to be edited.
- **Changing a graph can take more memory** than in the usual form, and so can `Verify::Now`, because chunks that were put together again stay in memory. In one program that added to a graph of about 5 million occurrences it was 7.8 GB and not 6.4.
- **Compacting still loads what it compacts.** Only an import is written while it arrives. It also makes the list of edits of every commit again. With 400 commits of 50 edits each, scattered over 100,000 occurrences and 300,000 uses, that took 10.1 to 12.9 seconds and not 7.6. Other graphs can give another ratio. A load with `Verify::Now` keeps every list in memory at its full length, and nothing limits their sum. `Repository::damaged_blocks` makes them all too, so a forged file can take any amount of time there. So open a file that somebody else made with `Verify::OnRead`.
- **A commit of more than 16 MiB can hold up other writers** if somebody compacts or drops an index while its packs are written. Then they can have to be written again, under the lock. So is a commit that makes objects again which its store already holds, for example from a commit that was never published. Whoever wants to write meanwhile waits, and is refused as busy after five seconds. Otherwise the lock is held for a moment only.
- **Windows is [not supported](ordered2.md#on-windows),** as for every repository.

The bytes are described in [the dense form of a pack](dense-format.md). [A reader in Python](../scripts/dense_reader.py) was written from that page and is compared with the engine in every check.
