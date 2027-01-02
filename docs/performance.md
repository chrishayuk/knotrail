# Measuring the grid

**The first two sections are a record of ordered1,** which the engine had up to v0.8.0. Their figures were measured between v0.1.0 and v0.2.0 with the example `grid`. That example is no longer in this tree, so the commands need a checkout of v0.8.0 or before.

```sh
cargo build --release --locked -p knotrail --all-features --example grid
python3 scripts/benchmark.py --repeat 15
```

The [grid](https://github.com/chrishayuk/knotrail/blob/v0.8.0/examples/grid.rs) has two outgoing slots per node, a shared destination and two complete publications. A fresh process per size builds an original, edits a target, commits, closes, reopens, audits, checks an unaffected route and repeats a two-hop read from the same start 10,000 times. Every read emits six ordered contributions including their weight bits. The test checks the query projection too.

These figures are medians of 15 fresh processes per size, or 7 at one million nodes, on shared macOS arm64 hardware with Rust 1.98, release mode and bundled SQLite. Times are wall milliseconds. Size columns are bytes. Peak RSS is the largest observed.

| Nodes | Snapshot | SQLite main file | Peak RSS | Construct | Revise | Reopen | 10,000 walks |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 196,076 | 405,504 | 5,636,096 | 0.12 | 1.27 | 0.56 | 3.46 |
| 10,000 | 1,960,076 | 3,936,256 | 21,659,648 | 1.22 | 8.91 | 4.33 | 3.84 |
| 100,000 | 19,600,076 | 39,251,968 | 122,011,648 | 13.37 | 79.87 | 41.40 | 4.12 |
| 1,000,000 | 196,000,076 | 392,392,704 | 1,162,641,408 | 150.78 | 695.27 | 411.40 | 4.44 |

Construct includes generating and encoding rows. Revise includes full reconstruction, verification and synchronous transaction commit. Reopen includes reading and checking the tip and admitting the borrowed view. Audit and the historical read occur separately. Repeated walks include result vector allocation and exclude admission. Peak RSS includes the writer, reader, database and multiple retained snapshots. File lengths exclude transient journals and filesystem allocation overhead.

This is a workload description and a smoke test. The host was shared, the query was fixed and cache state was uncontrolled. Every walk starts at the same node, so walk times say nothing about access to cold or scattered rows. Repeat before making performance decisions. The full revision and validation costs grow with total state even for one changed slot. There is no inference throughput or general discovery claim.

## Cost of admission hashing

Publishing used to hash the child twice and its parent once, in portable software on arm64. `sha2` 0.11 selects the CPU's SHA-256 instructions at run time without a C or assembly build step. Publication now derives the child's root once and validates the same borrowed bytes. The parent is still rehashed and fully validated on every publication, and every read still verifies its requested root.

Three builds were interleaved in one session. Median milliseconds, with the full observed range for the final build.

| Nodes | Phase | Before | CPU instructions | Plus one child hash | Range | Speedup |
|---:|---|---:|---:|---:|---:|---:|
| 1,000 | Revise | 2.47 | 1.32 | 1.27 | 1.10–1.49 | 1.9× |
| 10,000 | Revise | 20.30 | 9.73 | 8.91 | 8.17–9.30 | 2.3× |
| 100,000 | Revise | 190.89 | 87.66 | 79.87 | 77.08–84.66 | 2.4× |
| 1,000,000 | Revise | 1,813.97 | 780.00 | 695.27 | 682.66–725.06 | 2.6× |
| 1,000 | Reopen | 1.25 | 0.54 | 0.56 | 0.51–0.63 | 2.2× |
| 10,000 | Reopen | 11.45 | 4.33 | 4.33 | 4.15–4.37 | 2.6× |
| 100,000 | Reopen | 109.87 | 41.52 | 41.40 | 40.46–42.70 | 2.7× |
| 1,000,000 | Reopen | 1,105.17 | 410.84 | 411.40 | 407.80–417.92 | 2.7× |

Repeated against the released v0.1.0 source after rebasing, on the same machine under heavier load. Both builds were interleaved, with 15 runs per size and 7 at one million nodes. Times are median milliseconds with ranges.

| Nodes | Revise, v0.1.0 | Revise, after | Speedup | Reopen, v0.1.0 | Reopen, after | Speedup |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 5.02 (3.79–7.76) | 2.24 (1.82–2.92) | 2.2× | 2.44 (2.00–3.27) | 1.04 (0.86–1.28) | 2.3× |
| 10,000 | 37.76 (32.97–53.23) | 17.96 (14.22–23.76) | 2.1× | 21.13 (18.24–29.46) | 9.39 (6.89–11.88) | 2.3× |
| 100,000 | 284.64 (194.26–422.34) | 103.21 (77.41–175.29) | 2.8× | 152.97 (110.09–322.09) | 51.76 (40.62–107.50) | 3.0× |
| 1,000,000 | 2,983.11 (1,807.75–3,755.35) | 1,028.95 (995.44–1,242.55) | 2.9× | 1,632.04 (1,109.48–2,691.84) | 643.67 (582.52–1,396.63) | 2.5× |

Compare builds within a session only. Absolute times differ between the two sessions because the host was shared.

Construction and walks did not change beyond noise. The format did not change: old and new builds produce identical snapshots, and each audits, extends and restores journals written by the other. Processors without SHA-256 instructions use the portable implementation. Revision cost still grows with total state.

## One small change in a graph of any size

The [isolated example](../examples/isolated.rs) builds blocks of ten operations that do not touch each other. A change can reach the ten in its block, and an observation also the ten that were observed a tick earlier.

```sh
cargo run --release --locked -p knotrail --example isolated --features compute -- 420000
```

Median milliseconds of 50 changes in blocks far apart. The middle run of three, or a single run for the largest size, on the same machine as below, shared with other work.

| | 10,000 operations | 1,000,000 | 4,200,000 |
|---|---:|---:|---:|
| Uses | 24,000 | 2,400,000 | 10,080,000 |
| Change one connection | 0.059 | 0.081 | 0.091 |
| Observe one value | 0.076 | 0.093 | 0.102 |
| The same, refused by a budget | 0.038 | 0.048 | 0.052 |
| Replace one result | 0.040 | 0.049 | 0.051 |
| List what is pending, nothing being so | < 0.001 | < 0.001 | < 0.001 |
| Create a session | 4.1 | 595 | 2,592 |
| First tick, which runs everything | 43 | 5,694 | 26,210 |

Up to version 0.5.1 a refused observation looked at every operation, and so did listing what is pending. With a million operations they took 131 and 87 ms. A pass keeps the chunks of the graph open that it reads. That saves about 30% in every row that runs or examines something.

**Memory is what limits the size.** See [how much a session takes](#memory). Changes here come after the first tick only. A change to a connection runs again at every tick so far, so its cost grows with them.

### Memory

```sh
cargo run --release --locked -p knotrail --example memory --features compute -- 100000
cargo run --release --locked -p knotrail --example memory --features compute -- 100000 10
```

Bytes for each operation of a million, with one small value and 2.4 uses each. The peak falls in the first tick, which runs everything.

| | Version 0.5.4 | Version 0.6.0 | 0.6.0, in ten parts |
|---|---:|---:|---:|
| The graph | 227 | 227 | 227 |
| Graph and session | 623 | 485 | 485 |
| Highest during the first tick | 1,584 | 731 | 575 |
| Memory of the whole process, GB | 1.83 | 1.24 | 0.80 |

Version 0.7.0 notes what operations looked at. That takes 8 bytes more for the graph and session, and 12 more at the peak, measured with two million operations. With 4.2 million operations the highest figure of 0.6.0 was 738 bytes and the process took 5.1 GB, before 8.5 GB. So it grows in proportion, and a call can be held to [a ceiling](#a-ceiling-on-memory).

The third column computes the first tick with `Evaluation::OnDemand` and one `demand` for each tenth. Then little is needed at any one time beyond what the session keeps, and finding out what a change can reach becomes the peak. It takes about as long.

Older notes give 2.7 GB for a million operations. That was the largest resident size, in which macOS also counts pages that were already freed.

### A ceiling on memory

```sh
cargo run --release --locked -p knotrail --example ceiling --features compute -- 100000 4
```

The [example](../examples/ceiling.rs) counts what its program allocates, and `Budget::stop` ends a call once that is over a ceiling. It stops the first tick, which runs everything, at 16 ceilings from 1% to 99% of what the call needs. Each operation has a result of 512 bytes.

| | 1,000 operations | 100,000 | 400,000 |
|---|---:|---:|---:|
| Threads | 1 | 4 | 1 |
| Passed the ceiling by at most, version 0.7.3 | 86 KB | 11,308 KB | 45,226 KB |
| Version 0.7.4 | 11 KB | 932 KB | 3,691 KB |

Creating the session takes no more than the session keeps. After every stop the memory was back to what it was before the call. The most is passed while the engine lists what a change reaches, about 10 bytes for each operation. Later in the call it is about one result per thread. A single operation that allocates much has to ask `call.is_stopped()` itself. The count is of bytes that were asked for, so the process is larger.

### How soon a stop takes effect

```sh
cargo run --release --locked -p knotrail --example isolated --features compute -- 100000 stops
```

This stops the first tick, which runs everything, at 19 evenly spaced moments. Milliseconds from then until the engine notices and until the call returns with everything undone. Three rounds, worst case over all of them:

| | 10,000 operations | 1,000,000 |
|---|---:|---:|
| The whole tick | 44 to 60 | 5,566 to 7,468 |
| Noticed, median | < 0.001 | < 0.001 |
| Noticed, worst | 0.4 | 184 |
| Returned, median | 1.2 to 1.6 | 152 to 195 |
| Returned, worst | 2.1 | 454 |

Freeing what the call had finished takes most of the time to return. Up to version 0.5.3 a stop could go unnoticed for half a second with a million operations, because the engine did not ask while it sorted the results of a wave.

## Trying a change and taking it back

The [trials example](../examples/trials.rs) replaces the first of ten operations that read each other, looks at every value that differs, and takes all of it back. It does so at 200 places.

```sh
cargo run --release --locked -p knotrail --example trials --features compute -- 1000000
```

| Operations in the graph | Ran again | Changes undone | Median trial, ms | The same for good, ms |
|---:|---:|---:|---:|---:|
| 10,000 | 9 | 31 | 0.065 | 0.050 |
| 100,000 | 9 | 31 | 0.073 | 0.055 |
| 1,000,000 | 9 | 31 | 0.078 | 0.058 |

Each time is the median of three processes, on an M3 Max that was busy with other work. Single processes ranged from 0.057 to 0.109 ms, without an order by size. The counts are exact. So a trial costs what the change reaches, whatever the size of the graph. The first tick, which computes everything, took 0.04, 0.43 and 5.1 s.

### Trying one change after another

A search tries many changes on one small graph, and each reaches much of what the last one did. The [tries example](../examples/tries.rs) does that on two graphs. The board has 1,723 operations: cells, matches that read a few cells each, terms that add matches, and a sum of all terms. Only values count there, and provenance is not traced. The chain has 200 operations that each read up to three before them, with all history. A trial replaces one result, or observes a new tick.

```sh
cargo run --release --locked -p knotrail --example tries --features compute -- 1000
```

| Trial | Examined | Ran again | Thousand instructions, before | After | Fewer | Allocations, before | After |
|---|---:|---:|---:|---:|---:|---:|---:|
| Board, replace | 109 | 42 | 7,720 | 3,425 | 56% | 2,511 | 1,609 |
| Board, observe | 150 | 43 | 8,170 | 3,923 | 52% | 2,702 | 1,811 |
| Chain, replace | 102 | 101 | 5,776 | 3,565 | 38% | 3,369 | 2,974 |
| Chain, observe | 200 | 102 | 10,121 | 6,342 | 37% | 5,394 | 4,671 |

Each figure is the mean of 1,000 trials in one process on an M3 Max with macOS, the only system on which the example counts instructions. Two runs of the same program differed by less than half a percent. The machine was too busy for times to say much, so none are given. "Before" already hashes uses as they are stored.

Most of the saving on the board comes from two things:

- **What a trial read is kept for the next one:** occurrences, rows, who reads them, and what the consumer said of each use. Reading them again took about two fifths of the instructions of a trial on the board.
- **Results are found by the first word of their cause.** A cause is a digest, so hashing all of it again gained nothing.

The chain gains less, because nearly all that it examines runs again.

## A pattern query on both formats

**A record.** Measured on 27 December 2026 at commit `e97d8bb`, after v0.8.0, when the engine still ran queries on ordered1.

Instructions of one query on ordered1 and on ordered2, for the same graph. Every node has three uses of scattered targets. One more node has a row of 10,000 uses, and one is read by 10,000 others. Queries for the first four rows are the mean over 1,000 starts by ID, and the last two go over the whole graph and count. The segment of ordered2 was checked when it was attached:

| Query | Visits | ordered1, 100,000 nodes | ordered2 | ordered1, 1,000,000 nodes | ordered2 |
|---|---:|---:|---:|---:|---:|
| Forward, 1 hop | 4 | 6,200 | 120,000 | 6,400 | 165,000 |
| Forward, 1 to 3 hops | 41, 40 | 66,000 | 766,000 | 67,000 | 1,186,000 |
| Backward, 1 hop | 3 | 6,300 | 218,000 | 6,600 | 281,000 |
| Backward, 1 to 3 hops | 41, 40 | 67,000 | 5,298,000 | 68,000 | 2,712,000 |
| The long row | 10,001 | 14.0 million | 17.5 million | 14.7 million | 19.1 million |
| Readers of the busy node | 10,001 | 14.1 million | 60.3 million | 14.5 million | 60.5 million |
| Readers of a target of the long row | 5 | 14,700 | 5.0 million | 15,000 | 5.0 million |
| The long row, refused after 10 visits | 10 | 17,000 | 64,000 | 17,000 | 66,000 |
| All nodes, forward | 420,002 and 4,020,002 | 0.53 billion | 0.80 billion | 5.2 billion | 8.1 billion |
| All nodes, backward | the same | 0.53 billion | 2.0 billion | 5.3 billion | 19.7 billion |

**A small query costs 12 to 43 times as much on ordered2,** and up to 80 times where it meets the long row. It finds its way through several levels of chunks for every node, and each query begins without any of them. Over many visits the chunks are there already, and it is 1.2 to 1.6 times forwards and about 4 times backwards. Ten times the nodes cost a small query on ordered2 up to 1.6 times as much, and on ordered1 next to nothing.

**A long row costs whoever asks for its targets.** The slots are only in the row, so five visits read all 10,000 uses. A query does so once. **In the worst case measured, two visits read a row of 1,000,000 uses.** That took 518 million instructions, against 10,000 on ordered1. The visits do not prevent this, and `Limits::reads` does. `Answer::reads` shows how many there were. Where three hops backwards meet that row, they pay for it too, which is more often in the smaller graph.

**Opening is the other way round.** `Snapshot::open` of ordered1 checked the whole graph, with 0.31 and 2.9 billion instructions. Attaching the segment and checking it takes 0.07 and 0.69 billion. Mounted, it took 8,000 to 21,000, and then each chunk is checked when a query reads it, which adds up to 18 percent to the small queries here.

Printed on one M3 Max, on macOS only, by `cargo test --release --features query --test query_costs -- --ignored --nocapture`. That test now measures ordered2 alone. Counts of instructions vary by a few percent between runs. Times were not taken, because the machine was shared.

## Waiting and learning

The [rates example](../examples/rates.rs) takes a number of occurrences and ticks. Occurrences form chains of ten. In the first half every chain waits for an observation. In the second half one operation changes a weight at every tick.

```sh
cargo run --release --locked -p knotrail --example rates --features compute -- 1000000 10000
```

One million occurrences and 10,000 ticks, on an M3 Max with 128 GB shared with other work. Each figure is the median of three processes, with their range.

| Phase | Milliseconds | Range |
|---|---:|---:|
| First tick, everything ends up waiting | 5,578 | 5,492–5,892 |
| Median tick without news, a million waiting | 0.0002 | 0.0002–0.0003 |
| Median arrival that completes a chain of ten | 0.0587 | 0.0574–0.0636 |
| Median time to take that arrival back | 0.0481 | 0.0475–0.0523 |
| Median tick that learns one weight | 0.1784 | 0.1771–0.1784 |
| 99th percentile of the same | 0.2580 | 0.2443–0.2810 |
| Correct the last tick | 0.154 | 0.152–0.323 |
| Correct the middle tick, 5,000 graphs derived again | 727 | 714–745 |

Peak memory was 4.0 GB. These chains are synthetic and short, so a change reaches at most nine other operations. Cost follows what a change can reach, which on a densely connected graph can be everything. [Larger runs](compute.md#operations-that-edit-the-graph) used an earlier version of this program.

## Publishing small commits

**Every sixteenth publication joins segments, and first reads the page of every part in the database.** So its cost grows with what is in the database and not yet in packs, whatever the number of commits. Larger commits get there sooner. [What it is for](ordered2-format.md#segments-in-the-database) is on the format page: damage in these pages would otherwise be made worse. A publication writes no more bytes than before.

One occurrence is changed for each commit, about 1 KB. Before is the same without this check and the smaller ones that came with it. Instructions are the mean of 256 publications, in millions. A publication that joins is the median, in milliseconds, without the wait for the disk (`Durability::System`).

| Commits | Parts not packed | Instructions before | Now | One that joins before | Now |
|---:|---:|---:|---:|---:|---:|
| 500 | 160, 0.6 MB | 1.2 | 1.5 | 0.46 | 0.37 |
| 2,000 | 620, 2.5 MB | 1.2 | 1.8 | | |
| 8,000 | 2,500, 10 MB | 1.1 | 2.6 | 0.40 | 5.3 |
| 20,000 | 6,100, 25 MB | 1.3 | 4.6 | 0.43 | 10.1 |
| 60,000 | 18,000, 74 MB | 2.0 | 10.3 | 0.34 | 17.8 |

Spread over all publications that is about 1 ms for each at 60,000. **The first join after opening took 98 to 150 ms there,** in three runs, since nothing is in the cache of the connection yet.

**It ends when the parts become a pack.** A segment that would be longer than 16 MiB is a file of its own, which with these commits happens at 65,536 by calculation. A compaction ends it earlier.

Measured on an M3 Max, on macOS only, with other work on it (a load of 6 to 21). Times for 2,000 commits were not taken.

## Saving a session

**Measured with v0.8,** which saved a session in a file beside the repository and published each graph in a transaction of its own. The table has not been taken again since a session is saved with its graphs.

**Saving this example is much slower now,** because the history of every total grows at every tick and a save writes a row for each occurrence and tick. A limit on the bytes of saved results bounds that.

The [saving example](../examples/saving.rs) takes a number of occurrences and ticks. Each tick changes one occurrence. After a first save, the session is saved again after each of 50 more ticks.

```sh
cargo run --release --locked -p knotrail --example saving --features compute,sqlite -- 1000 10000
```

The same machine, shared with other work. Each figure is the median of three processes. Each later save is itself the median of 50.

| Occurrences | Ticks | First save, ms | Later save, ms |
|---:|---:|---:|---:|
| 1,000 | 1,000 | 15 | 4.8 |
| 1,000 | 10,000 | 79 | 5.2 |
| 10,000 | 1,000 | 64 | 5.2 |
| 100,000 | 100 | 3,541 | 6.9 |

A third number limits the bytes of results in the file. With 1,000 occurrences, 10,000 ticks and room for half of the results, a later save took 8 ms and wrote 2 results, in one run on a busy machine. Before the limit was handled in steps, it took 125 ms and wrote 16,596.

Version 0.4.0 took 833 and 977 ms per later save in two runs of the first row, and 9,197 ms in one of the second. Most of what is left is the time until the drive confirms the write.

## A hundred thousand ticks with limits on memory

A synthetic session of 74 occurrences that learns: 64 cells of 8 bytes, 8 terms that read eight cells each, a total that reads the terms and its own value of the tick before, and one operation that learns a commit at every tick. Each tick observes four cells. Every tenth is followed by a correction ten ticks back, and every hundredth by a save. `held_ticks` was 50, `held_evidence` and `Store::hold_at_most` 4 MB each. v0.9.0 has none of these. Saved results were limited to 64 MB in both. All values, graphs and causes that the program compares were the same in both versions.

**Memory,** as the most physical memory of the process until then, in MB. A correction comes after an opening in a new process, so it includes that:

| | v0.9.0 | With limits |
|---|---:|---:|
| Training, with its saves | 643 | 105 |
| Opening | 466 | 68 |
| Correction 1,000 ticks back | 477 | 70 |
| Correction of the first tick | 3,920 | 65 |

The 105 MB are short peaks when segments are joined, which no limit bounds.

**What it costs,** in thousand million instructions of the process:

| | v0.9.0 | With limits |
|---|---:|---:|
| Training, with its saves | 910 | 809 |
| Opening | 80 | 306 |
| Correction 1,000 ticks back | 0.3 | **642** |
| Correction of the first tick | 295 | 747 |

**Seconds,** on a quiet Mac, one run of each. The dense plan does not learn, and is described below:

| | Learning, v0.9.0 | Learning, with limits | Dense, v0.9.0 | Dense, with limits |
|---|---:|---:|---:|---:|
| Training, with its saves | 91.8 | 77.7 | 346.3 | 202.0 |
| A save at the end | 0.100 | 0.070 | 0.424 | 0.197 |
| Opening | 6.5 | **25.8** | 4.3 | 3.6 |
| The first save after opening | 0.034 | 0.056 | 0.181 | 0.274 |
| Correction 1,000 ticks back | 0.044 | **46.5** | 0.010 | **31.9** |

- **A correction behind `held_ticks` is the price of the limit.** Here the total goes on from its own value, so everything from the first tick on is computed again, however few results change. Without a limit that correction took about two thousand times less. [What helps against that](compute.md#limits-on-memory).
- **A tick by itself costs more with limits, and here the saves make up for it.** Without its save it took 1.9 million instructions in v0.9.0 and 2.5 with limits in the first 10,000 ticks, and 2.4 and 4.4 in the last.
- **Opening takes more with so tight a limit.** It read 30.6 GB from files, much of it the same bytes again, against 1.0 in v0.9.0. The 4 MB for the graph leave too little room for the directories that say where 384,000 objects lie. Without that limit it is 1.1 GB, and a larger one is in between.

**Two plans that do not learn,** with the same limits, the same graph for the rest and no corrections on the way. In the dense one all 64 cells are observed at each tick. The other observes four, as above, and makes a checkpoint every 100 ticks:

| | Dense, v0.9.0 | Dense, with limits | Checkpoints, v0.9.0 | Checkpoints, with limits |
|---|---:|---:|---:|---:|
| Most memory in training, MB | 2,283 | 32 | 253 | 84 |
| Most memory in opening, MB | 739 | 47 | 276 | 46 |
| Most memory in a correction 1,000 ticks back and its save, MB | 740 | 58 | 370 | 53 |
| Most memory in a correction of the first tick and its save, MB | 7,865 | 69 | 605 | 77 |
| Training, thousand million instructions | 3,698 | 2,184 | 13,116 | 12,703 |
| Opening | 17.9 | 14.3 | 43.0 | 5.4 |
| Correction 1,000 ticks back | 0.12 | **433** | 0.12 | **40** |
| Correction of the first tick | 409 | 439 | 26 | 41 |

**Regular checkpoints get dearer the longer the history is, in both versions.** Training to 50,000 ticks took 1,889 thousand million instructions in v0.9.0 and 1,779 with limits, and to 100,000 ticks 13,116 and 12,703, about seven times as much. **The same run with limits and without checkpoints took 150,** so nearly all of it is for the checkpoints. The cause is not known yet. So with a history that long, make checkpoints seldom.

**Where v0.10 is dearer than v0.9.0, in million instructions.** Everything is observed at each tick, with a save after every ten:

| | 2,000 ticks, v0.9.0 | 2,000, with limits | 10,000 ticks, v0.9.0 | 10,000, with limits |
|---|---:|---:|---:|---:|
| A tick at the end, with its part of a save | 31.7 | **37.4** | 59.8 | 57.4 |
| A save at the end | 292 | **344** | 574 | 544 |
| The first save after opening | 59 | **103** | 177 | **366** |

- **In a short run a tick and a save take more,** and a save also reads more: it looks at what it wrote and at what stood there before. In a long one it no longer reads the whole log each time, and at 10,000 ticks that has made up for it.
- **The first save after opening takes about twice as much,** 1.7 to 2.5 times in all plans of 2,000 and of 10,000 ticks, with and without limits.

The figures with limits are those of v0.10.0 as it was before the last changes of documents, commit `caa28c22`. Each was run once, and all but the seconds on a shared Mac under load. The most memory of a process varies from run to run: training that learns gave 100 to 105 MB with limits in three runs, and 643 and 704 in v0.9.0.

## How large the limit on saved results should be

`Sessions::of` takes the most bytes that saved results may have, for all sessions in the repository together. **The limit changes time and memory, and never an answer.** Two facts decide it:

- **Below what the last tick needs, every restart pays at its first tick,** and that can be the whole history.
- **Above that, a small limit is cheap until a change goes deep.** Then one call can compute the whole history again, once, and not more. In the first table below a change of 555 operations took 499,445 more, and about 2 s in place of 4 ms.

So the smallest sensible limit is what the next tick needs, with a margin. That is the last tick, and earlier ones too if a use reaches back several ticks. If you often change the past, or if your operations are expensive, take a larger one or none.

### Choosing one

A saved result takes the bytes of its value and about 210 more. The [example](../examples/limits.rs) works out a limit like this:

```rust,ignore
/// Room for everything that holds now, and for all that changed in the last ticks.
fn limit(value: u64, occurrences: u64, changed_each_tick: u64, ticks_back: u64) -> u64 {
    (value + 250) * (occurrences + changed_each_tick * ticks_back)
}
```

Count every occurrence once, also those that hardly ever change: the last tick needs them all. Take `ticks_back` from how far back your corrections usually go. For `changed_each_tick`, save after one more tick and read `Sessions::written()`: take the larger of `rows` and `results`. `Sessions::held` says how many bytes there are now.

**With several sessions in one repository, the sum of their limits is not enough.** Room is taken from whatever ended at the lowest tick number, in any session. What holds at the last tick of each session goes last. So a long session drives the past of a short one out, and it does not matter which was saved last.

Measured with 200 totals in each session, one of 100 ticks and one of 1,000. All of them change at every tick, and a correction goes 5 ticks back in the short one:

| | Limit | Computed again by a tick | By the correction |
|---|---:|---:|---:|
| The short one alone | 0.51 MB | 0 | 0 |
| Both, the two limits added | 1.03 MB | 0 | 95 |
| Both, half of what the rule below gives | 21.5 MB | 0 | 95 |
| Both, by the rule | 43.0 MB | 0 | 0 |

The rule: find the earliest tick that you want to keep in any session. The limit has to hold everything that all sessions have from that tick on, and one result of every occurrence of each. Here that is nearly the whole long session. So give sessions of very different length a repository each. Adding the limits was enough for two sessions of the same length.

| Workload | Limit |
|---|---|
| Changes are recent, the history is long, processes start often | Small: the last tick and the ticks that you usually correct |
| Large values and cheap operations | Small, since every result kept costs its value in the file, at opening and in memory |
| Many occurrences and few ticks | Room for a result of every occurrence, which is most of the file anyway |
| Everything reads its own value of the tick before | Small, about ten ticks: see [below](#when-everything-rests-on-its-own-value-of-the-tick-before) |
| Changes far back are common, or operations are expensive | Large or none, if opening and memory allow it |

**There is no size that suits everyone.** 1.5 MB was good for one of the cases below, with 2,000 occurrences, small values and nothing that reads an earlier tick. In the wide case below it is too little for a single tick.

**Between the last ticks and everything there is often little to gain.** If occurrences read what they were a tick before, a result that is gone needs all those before it. So the cost does not rise slowly with the depth of a change. It jumps once the change is further back than what was kept. If nothing reads an earlier tick, a deep change stays cheap: 75 operations in place of 54 in the middle of the last case below, with 1.5 MB.

### Seeing that it is too small, and bounding it

`Session::spent().restoring` says what the last call computed again because it was lost. If it is large after ordinary calls, and not only after a rare deep change, the limit is too small.

`Options::restoring` bounds it. A call that needs more is refused as `Measure::Restoring` and changes nothing. Then `settle` does the work in steps. Each call to it keeps what it did, if the bound is enough for one tick:

```rust,ignore
session.change_options(|options| options.restoring.operations = most);
// Refused as Refusal::Budget(Measure::Restoring, _) if it needs more.
session.intervene(&graph, tick, node, Some(value))?;
// Then call this until it is no longer refused, and make the change again.
session.settle(&graph)?;
```

After each refusal `Session::settling` says up to which tick it came. If the bound is too small for even one step, the refusal is `Refusal::NoProgress` and says what the step needs. Calling it again would not help then.

The example does this in `change_in_steps`. In the long case without any saved result it took 50 calls of up to 10,000 operations, 25% more instructions than one call, and half its peak memory. `settle` brings back everything that is lost, also what the change does not need. In the wide case that is 400,000 operations, and the change alone needs 2,845.

**The memory of a running session does not follow the limit.** It is about the results in the file. What a call computed again stays in the session, so another change there computes nothing again. In the long case with 0.8 MB, a session held 3.0 MB after opening and 106 MB after one deep change. `release` gives results before a tick up, and brought it to 7.7 MB. They are lost to later calls then. Opening again after a save does the same.

### What it costs

```sh
cargo run --release --locked -p knotrail --example limits --features compute,sqlite
```

Occurrences stand in layers of which each reads two of the layer below. Those at the top also read themselves one tick before, so a change goes on to the last tick. That is the worst case for a small limit. Two inputs are observed at each tick, and the session is saved every 50 ticks. Every step begins with a session that was just opened. Peak heap is what is beyond the graph. One change is a hundredth of the ticks before the end, one in the middle and one a hundredth after the start.

Each cell gives the operations that the call needs by itself, + those computed again, and millions of instructions in brackets. Other work on the machine hardly changes these figures, and it does change times. Instructions are counted on macOS only.

**Long and narrow:** 100 occurrences, 5,000 ticks, values of 8 bytes.

| Limit | File, MB | Opening | Peak heap at opening, MB | Change near the end | In the middle | Near the start |
|---|---:|---:|---:|---:|---:|---:|
| None, 80.7 MB held | 106.5 | 13,873 | 181 | 555 + 0 (44) | 25,045 + 0 (1,846) | 49,535 + 0 (3,662) |
| 8.1 MB | 13.5 | 880 | 16.1 | 555 + 0 (43) | 25,045 + 429,948 (31,431) | 49,535 + 405,458 (36,851) |
| 0.8 MB | 3.6 | 159 | 5.5 | 555 + 494,938 (26,486) | 25,045 + 470,448 (27,671) | 49,535 + 445,958 (29,134) |
| 52 KB, the last tick | 1.6 | 89 | 4.5 | 555 + 499,167 (26,838) | 25,045 + 474,677 (27,865) | 49,535 + 450,187 (29,069) |
| 0 | 1.5 | 83 | 4.4 | 555 + 499,445 (28,256) | 25,045 + 474,955 (28,157) | 49,535 + 450,465 (28,444) |

**Wide and short:** 20,000 occurrences, 20 ticks, values of 8 bytes.

| Limit | File, MB | Opening | Peak heap at opening, MB | Change near the end | In the middle | Near the start |
|---|---:|---:|---:|---:|---:|---:|
| None, 12.0 MB held | 21.5 | 1,209 | 30.3 | 55 + 0 (8) | 145 + 0 (12) | 235 + 0 (25) |
| 10.3 MB, the last tick | 19.3 | 1,103 | 23.7 | 55 + 0 (8) | 145 + 0 (13) | 235 + 276 (45) |
| 1.2 MB | 7.6 | 172 | 5.1 | 55 + 2,566 (135) | 145 + 1,595 (80) | 235 + 348 (37) |
| 0.12 MB | 6.2 | 67 | 3.0 | 55 + 2,766 (151) | 145 + 2,755 (144) | 235 + 2,665 (118) |
| 0 | 6.0 | 55 | 2.7 | 55 + 2,845 (157) | 145 + 2,755 (136) | 235 + 2,665 (112) |

**Large values:** 200 occurrences, 300 ticks, values of 4,096 bytes.

| Limit | File, MB | Opening | Peak heap at opening, MB | Change near the end | In the middle | Near the start |
|---|---:|---:|---:|---:|---:|---:|
| None, 139 MB held | 156.6 | 1,839 | 147 | 85 + 0 (9) | 1,545 + 0 (129) | 3,005 + 0 (283) |
| 13.9 MB | 33.6 | 204 | 19.3 | 85 + 0 (9) | 1,545 + 37,929 (2,041) | 3,005 + 36,483 (2,115) |
| 1.7 MB, the last tick | 6.7 | 47 | 7.0 | 85 + 42,892 (2,300) | 1,545 + 41,449 (2,301) | 3,005 + 39,980 (2,283) |
| 1.4 MB | 5.9 | 43 | 6.6 | 85 + 42,998 (2,287) | 1,545 + 41,573 (2,333) | 3,005 + 40,079 (2,289) |
| 0 | 2.8 | 24 | 5.2 | 85 + 43,415 (2,882) | 1,545 + 41,955 (2,570) | 3,005 + 40,495 (2,285) |

A second change at the same place computed nothing again in any of them.

**These operations are very cheap ones.** They add up a few numbers, so most of what is counted is the engine. Yours decide the time: 499,445 operations of 1 ms each are more than eight minutes. With expensive operations, look at the count of operations and not at the instructions.

The first tick after opening and the first save, in the same form. A save computes nothing.

| | Limit | First tick | First save |
|---|---|---:|---:|
| Long | None | 88 + 0 (5) | 76 |
| | 8.1 MB | 88 + 0 (8) | 57 |
| | 0.8 MB | 88 + 0 (5) | 47 |
| | 52 KB | 88 + 0 (5) | 34 |
| | 0 | 88 + 500,012 (28,376) | 378 |
| Wide | None | 2,114 + 0 (219) | 479 |
| | 10.3 MB | 2,114 + 0 (227) | 636 |
| | 1.2 MB | 2,114 + 13,998 (1,201) | 1,293 |
| | 0.12 MB | 2,114 + 321,963 (20,383) | 461 |
| | 0 | 2,114 + 417,886 (25,362) | 299 |
| Large values | None | 134 + 0 (12) | 70 |
| | 13.9 MB | 134 + 0 (10) | 71 |
| | 1.7 MB | 134 + 0 (10) | 67 |
| | 1.4 MB | 134 + 0 (11) | 63 |
| | 0 | 134 + 60,066 (4,098) | 49 |

The limit does not change what the tick needs by itself. In the wide case 0.12 MB is less than one tick needs, so the tick computes 321,963 results again.

Elapsed times are from one run on a shared M3 Max with a load of 7 to 10, before the last changes to v0.9, so take them as rough. In the long case the change near the end took 4 ms without a limit, 5 ms with 8.1 MB and 2.1 s with 0.8 MB. Opening took 1.2 s, 71 ms and 11 ms.

### When everything rests on its own value of the tick before

A running total, a counter or a memory that carries over reads itself one tick before. So its provenance is new at every tick, also when nothing arrives and the value stays the same. **A save then writes a row for each occurrence and tick,** and not only for what changed: 1,000,000 rows for 1,000 occurrences and 1,000 ticks. Unlimited results are not suited to this work.

In the [example](../examples/totals.rs) a save after one more tick writes 1,000 rows and 2 results, as `Sessions::written()` says. **That `rows` is far larger than `results` is a sign of it only with `Dependence::Value`,** as here. With `Dependence::History`, which is the default, a new provenance is a new result too. Then both numbers are high, and the file grows faster still. So look at whether `rows` stays near the number of occurrences when little arrives.

```sh
cargo run --release --locked -p knotrail --example totals --features compute,sqlite -- 1000 1000 1500000
```

1,000 totals of 8 bytes, and one observation at each tick. The whole history is saved once, and then again after each of 50 more ticks. Each figure is the median of three runs, with the lowest and highest in brackets. A later save is itself the median of 50. The M3 Max was shared, with a load of 5 to 40, and the drive was busy too. So the times are rough, and the instructions are the better measure.

| Ticks | Limit | First save | Instructions of it, millions | Later save, ms | File, MB |
|---:|---|---:|---:|---:|---:|
| 100 | v0.8.0, none | 0.04 s (0.03 to 0.39) | | 23 (7 to 34) | |
| | 1.5 MB | 0.58 s (0.23 to 0.62) | 718 | 38 (36 to 51) | 2.1 |
| | 8 MB | 5.6 s (3.9 to 5.7) | 5,274 | 96 (84 to 115) | 9.3 |
| | 32 MB, never reached | 7.7 s (5.3 to 12) | 7,546 | 174 (118 to 244) | 17.6 |
| | None | 7.5 s (5.2 to 12) | 7,500 | 141 (96 to 155) | 17.6 |
| 1,000 | v0.8.0, none | 0.11 s (0.08 to 0.41) | | 10 (9 to 33) | |
| | 1.5 MB | 0.37 s (0.26 to 0.44) | 1,594 | 37 (30 to 44) | 2.4 |
| | 8 MB | 6.9 s (5.4 to 8.5) | 6,275 | 96 (89 to 109) | 9.7 |
| | 32 MB | 43 s (38 to 67) | 33,295 | 99 (98 to 118) | 46.3 |
| | None | 184 s (43 to 341) | 126,358 | 158 (134 to 227) | 177.6 |

**Saving this work is slower than in v0.8.0, also with a limit.** That is a regression.

What a limit costs afterwards, with 1,000 ticks. Every step but the first tick begins with a session that was just opened. A correction withdraws one observation. The operations are those that the call needs by itself, + those computed again.

| Limit | Opening, millions of instructions | Peak heap at opening, MB | First tick | Correction near the end | In the middle | Near the start |
|---|---:|---:|---:|---:|---:|---:|
| None | 7,811 | 280 | 1,000 + 0 | 11 + 0 | 525 + 0 | 1,039 + 0 |
| 32 MB | 2,876 | 70.6 | 1,000 + 0 | 11 + 0 | 525 + 525 | 1,039 + 11 |
| 8 MB | 735 | 18.4 | 1,000 + 0 | 11 + 0 | 525 + 525 | 1,039 + 11 |
| 1.5 MB | 152 | 3.1 | 1,000 + 0 | 11 + 0 | 525 + 525 | 1,039 + 11 |
| 0.1 MB, less than one tick | 29 | 1.1 | 1,000 + 599,550 | 11 + 1,039 | 525 + 525 | 1,039 + 11 |

A total reads only itself, so a correction computes again at most the ticks before it, for that one total. That took 5 to 10 ms in most runs. If your occurrences read each other, a deep correction costs much more, as in the long case above.

**Begin with room for about ten ticks.** Here one more tick of 1,000 totals takes about 0.11 MB, and 1.5 MB holds the last 13 ticks. To find your own setting, for this work or any other:

1. **What holds at the last tick:** the number of all occurrences, times the bytes of a value and 225. Count those too that never change.
2. **What each further tick adds:** save after one more tick and read `Sessions::written()`. It is `rows` times 104 bytes, and `results` times the bytes of a value and 121. Take ten of these ticks, or a few more than you usually correct. If a use reaches back several ticks, add as many as the longest one does. Begin with the sum of both steps. If the same inputs come again and again, a save finds results that are there already, and `results` is too low. Step 3 shows that.
3. **Try it.** Save the session if it runs, and **open the saved one with the new limit.** Call `settle`, save, and open it again. Run a tick and look at `Session::spent().restoring`. Open it again for a usual correction, and look again. Do not save these trials. If something large was computed again, double the limit and do all of this step again. **A larger limit alone brings nothing back,** and neither does saving on from the running session: it does not write again what was dropped after an earlier save. A session that was opened computes it in `settle`, and then saves it.
4. **Time a save.** If it is too slow, take a smaller limit, but never less than the next tick needs: step 1, and step 2 for as many ticks as the longest use reaches back. With 0.1 MB the first tick computed 599,550 results again.

Mixed work shows why step 1 counts everything. With 1,000 occurrences of which 50 change at each tick, ten ticks add only 0.12 MB, and what holds at the last tick takes 0.23 MB. With 0.17 MB in all, a tick computed 10,131 operations again. With the 0.35 MB that the steps give, neither a tick nor a correction 8 ticks back computed any.

**Saving more often does not remove the cost of a save.** Each one writes the rows of all ticks since the last, as far as the limit has room. Saved in small steps, every row is written once and most are soon removed again. All saves of the same 1,000 ticks together, medians of three runs with the lowest and highest:

| Limit | Saved | Rows written | Time of all saves | Instructions, millions |
|---|---|---:|---:|---:|
| 1.5 MB | once | 13,151 | 0.37 s (0.26 to 0.44) | 1,594 (1,593 to 1,595) |
| 1.5 MB | every 100 ticks | 141,668 | 5.7 s (4.7 to 14) | 20,735 (20,714 to 20,856) |
| 1.5 MB | every 10 ticks | 1,000,000 | 19 s (19 to 48) | 149,389 (149,065 to 150,056) |
| None | once | 1,000,000 | 184 s (43 to 341) | 126,358 (120,704 to 133,700) |
| None | every 100 ticks | 1,000,000 | 46 s (33 to 75) | 123,589 (123,148 to 124,444) |

Without a limit the work is nearly the same for one save and for ten. The times of these two overlap, so they do not show that ten saves are faster.

So save as often as you need to be safe against a stop, and not to make saving cheaper.

A larger page cache for SQLite is not offered as a setting. Since v0.10.0 a save that goes on from one before [no longer reads the whole log](compute.md#saving-in-the-repository).

### Opening without a limit is slower than in v0.8.0

**This is a regression.** Opening reads every saved result, its values too. An `Archive` of v0.8.0 read a value only when something asked for it. What the limit left there takes memory as well. The same history of 2,000 occurrences and 2,000 ticks on both, with values of 8 bytes and nothing that reads an earlier tick, measured with another program that is not in this repository:

| | Opening and first tick, millions of instructions | Elapsed | Peak heap, MB |
|---|---:|---:|---:|
| v0.8.0, no limit | 434 to 438 | about 0.5 s | 2.8 |
| v0.9, no limit | 27,538 to 27,564 | 7 to 14 s, by load | 446 |
| v0.9, 11.6 MB | 1,443 to 1,447 | about 0.45 s | 25 |
| v0.8.0, 1.5 MB | 366 to 367 | about 0.3 s | 2.8 |
| v0.9, 1.5 MB | 308 to 310 | about 0.07 s | 5.1 |
| v0.9, 0.5 MB | 200 to 201 | about 0.04 s | 3.1 |

So with a long history, set a limit. Since v0.10.0 opening with [`Options::held_ticks`](compute.md#limits-on-memory) does not read results outside of it. Opening that reads only what a call needs is not done yet.

### Files and first saves without a limit are larger than in v0.8.0

**This is a regression too.** Measured at `cd1b471` with a program that is not in this repository, values of 8 bytes and no limit:

| | After 200 ticks | After 2,000 ticks |
|---|---:|---:|
| Size of all files, against v0.8.0 | 4.3 times | 5.5 times, 828 MB against 150 |
| Read by the first save after a restart, with 585 new results | 47 MB | 318 MB |
| Written by the save after a change at the middle of the history | 122 MB, against 9.0 | 4.23 GB, against 87.9 MB |

With one tick the files took 1.22 times as much. **The rows that say where a result holds make the difference.** A result takes 136 bytes: 8 for its value, 32 each for the cause, the identity and the digest, and 32 for numbers. Each row that says where it holds takes 72, and 32 more if its provenance differs from the cause. On disk with the indexes, a result with one row takes 306 bytes, against 178 in v0.8.0. After 2,000 ticks there were 4.75 rows for each result, which made about 980 bytes against 177.

That save took 124 billion instructions, against 3.9 in v0.8.0. With a limit of 3 MB it wrote 23 MB and took 3.6 billion. So set a limit before a long history is corrected far back.

With a limit of 3 MB all files took 8.4 MB after 2,000 ticks. That drops old results, which are computed again when something needs them.

## Indexes beside a graph

[Two indexes](compute.md#opening-without-asking-the-consumer) let a session open without asking about every occurrence.

```sh
cargo test --release --locked -p knotrail --all-features --lib measure_indexes -- --ignored --nocapture
```

Each occurrence has one use of an earlier one, chosen at random. Bytes are those of the segments, with 48 for each object in the directory.

| Occurrences | Who reads an earlier tick | Graph, bytes | Declared index, bytes | Objects | Order index, bytes | Objects |
|---:|---|---:|---:|---:|---:|---:|
| 10,000 | Nobody | 1,802,128 | 528 | 4 | 58,176 | 326 |
| | One in ten | 1,829,752 | 19,448 | 64 | 58,176 | 326 |
| | Everybody | 1,882,176 | 176,968 | 635 | 58,176 | 326 |
| 100,000 | Nobody | 18,165,272 | 528 | 4 | 582,464 | 3,269 |
| | One in ten | 18,441,696 | 194,160 | 644 | 582,464 | 3,269 |
| | Everybody | 18,964,904 | 1,791,016 | 6,523 | 582,464 | 3,269 |
| 1,000,000 | Nobody | 182,511,440 | 528 | 4 | 5,887,304 | 33,240 |
| | One in ten | 185,276,864 | 1,952,992 | 6,551 | 5,887,304 | 33,240 |
| | Everybody | 190,507,960 | 17,999,352 | 65,981 | 5,887,304 | 33,240 |

So the first takes about 18 bytes for each occurrence that reads an earlier tick, and the second about 6 for every occurrence. A topic for one occurrence in ten adds about 94 bytes for each that has one.

**One edit** exchanges the row of one occurrence, so that it reads another one, and an earlier tick if it did not before. These are the new objects of each index.

| Occurrences | Declared: nobody | One in ten | Everybody | Order: nobody and one in ten | Everybody |
|---:|---:|---:|---:|---:|---:|
| 10,000 | 416 | 4,296 | 6,912 | 192 | 5,416 |
| 100,000 | 416 | 7,152 | 11,520 | 192 | 4,856 |
| 1,000,000 | 416 | 12,072 | 14,824 | 192 | 6,360 |

192 bytes are the root alone: no height had to change. An edit at the start of a long chain changes the heights of all that rests on it, which is not measured here.

**Finding ten readers** reads this many bytes, from the root of the index on:

| Occurrences | Ten of all read an earlier tick | The first ten, if one in ten does | The first ten, if everybody does | Ten under one topic |
|---:|---:|---:|---:|---:|
| 10,000 | 228 | 762 | 4,821 | 2,792 |
| 100,000 | 238 | 936 | 5,570 | 7,992 |
| 1,000,000 | 388 | 2,473 | 6,333 | 12,171 |

This was one run at commit `f05acec` on an M3 Max that others were using heavily, so no times are given. The bytes do not depend on that.

## A learner that is stopped and goes on

The [learner](../qualify/src/bin/learner/main.rs) predicts a number from eight named sensors. Every error moves its weights, and where errors stay large it adds an input to the graph. It has no storage of its own. The same learner on ordinary vectors, which uses nothing of the engine, says what every tick and every graph must be, bit for bit.

This goes through the ten steps of a consumer that learns, one by one, and prints what it found:

```sh
cargo run --release --locked -p knotrail-qualify --bin learner -- demonstrate NEW_DIRECTORY 500
```

| Step | Checked |
|---|---|
| 1. Create | One process writes the graph, another one opens it. |
| 2. Execute | 80 ticks. Each prediction and error is that of the reference. |
| 3. Learn | Weights move at every tick, and six inputs are added. Both are edits that results proposed. |
| 4. Persist only the changes | Each of 80 saves holds one tick, one graph and at most 24 results, in one transaction. In a graph ten times as large they take the same bytes. |
| 5. Stop | Some processes end by themselves. Three send themselves `SIGKILL` inside a save, at a chosen value: two among its ticks and one among its results. |
| 6. Reopen in another process | The next process to open finds the last complete save with its graphs, and runs nothing again. |
| 7. Continue | Later ticks are those of the reference. |
| 8. Reconstruct earlier revisions | Every graph is read through its parents and every result from the saved session, and nothing runs. |
| 9. Branch, intervene, compare, roll back | Three changes to the past are compared and taken back. Each is kept on a branch from the graph where it was made, and learns on. One more branch starts at the last graph. |
| 10. Match an independent reference | Eight courses, of which three are what a trial saw before it was dropped. |

A [test](../qualify/tests/learner.rs) runs this. **Step 5 is shown for processes only**, not for a machine that loses power. Random moments are a run by hand, `learner kills NEW_DIRECTORY 2000 200`. It has not been made since a session is saved with its graphs.

**Measured with v0.8,** which saved a session in a file beside the repository and published each graph in a transaction of its own. The figures have not been taken again since a session is saved with its graphs.

**What it costs over the size of the graph.** The second process, which starts where the first one ended. Each tick is saved, so 20 ticks are 20 saves, or 3 with ten million occurrences. Before is `main` without the v0.8 changes, and after is with them. Medians of one run each on a busy Mac:

```sh
cargo run --release --locked -p knotrail-qualify --bin learner -- measure NEW_DIRECTORY 1000000 20 all
```

| Occurrences | | 10,000 | 100,000 | 1,000,000 | 10,000,000 |
|---|---|---:|---:|---:|---:|
| One tick, ms | before | 12.9 | 309 | 2,576 | 25,373 |
| | after | 0.45 | 0.66 | 0.93 | 0.73 |
| One tick, once every result of the last one was asked for, ms | before | 1.1 | 7.3 | 139 | not run |
| | after | 0.72 | 0.88 | 1.3 | 0.84 and 13.6 |
| Save, ms | before | 30 | 26 | 20 | 15 |
| | after | 15 | 14 | 41 | 114 |
| Open, s | before | 0.04 | 0.47 | 3.9 | 36 |
| | after | 0.03 | 0.96 | 12.1 | 62 |
| Most memory in use, MB | before | 5 | 53 | 536 | 5,396 |
| | after | 2 | 19 | 196 | 1,961 |
| Evidence and results in a save, bytes | both | 720 | 720 | 720 | 624 |
| Graph in a save, bytes | both | 1,912 | 2,760 | 7,128 | 6,280 |
| First graph on disk, MB | both | 1.1 | 10.6 | 107 | 1,077 |
| Everything since then on disk, KB, after 40 ticks or 6 | both | 307 | 389 | 578 | 127 |

**With 100 million occurrences,** a first graph of 10.9 GB on disk, two processes went on after the one that made it. Each computed and saved three ticks, one run on the busy Mac:

| | The process with the first tick of all | The next one |
|---|---:|---:|
| Open, s | 870 | 486 |
| First tick, ms | 303,179 | 1.2 |
| Later ticks, ms | 1.1 | 1.0 |
| Save, ms | 117 to 129 | 89 to 127 |
| Evidence and results in a save, bytes | 624 | 624 |
| Graph in a save, bytes | 4,464 | 4,464 |
| Most memory in use, GB | 48 | 20 |

All six ticks were those of the reference. **So a tick and a save still cost what is new, and a restart costs 8 to 15 minutes and 20 GB.**

- **A tick costs what it touches**, about 25 results. Before, each one marked everything again that never was asked for. The very first tick of a graph still marks everything once, which took 8 s with a million occurrences and 51 s with ten in the single runs of the table. In three runs at commit `c2f9782` it took 1.0 to 1.2 s with a million and 15.6 to 20.6 s with ten.
- **The rows from before are single runs on a busy Mac.** A review that took out only the change that matters measured a third to a half of those times. So trust the counts below more than the ratio of the times.
- **The rows after are single runs too, and their times are those of the busy Mac.** They were measured again at commit `c2f9782` on 27 December 2026, on an M3 Max with a load of 9 to 25, in three runs each of the second process, `learner learn DIRECTORY main 20 1`, or `3 1` with ten million. With a million occurrences it opened in 1.7 to 1.9 s, a tick took 0.56 to 0.68 ms at the median and a save 22 to 27 ms. With ten million it opened in 25 to 45 s and a save took 17 to 31 ms. **The counts came out as in the table:** 196 and 1,961 MB of memory as the learner's own allocator counts it, 720 and 624 to 672 bytes of evidence and results in a save, 7,128 and 6,280 to 6,384 bytes of graph, and first graphs of 107 and 1,077 MB. The system counted 226 and 2,190 MB for the process, and 18.4 and 188 billion instructions. The sizes 10,000 and 100,000 were not measured again.
- **This holds on demand.** With `Evaluation::Eager`, the default, a new tick is computed as a whole, and after a restart all of it is in doubt. So the first one looks at every occurrence, and at earlier ticks where state is carried over.
- **An independent count agrees.** A tick after a restart took 0.95 and 10.6 billion instructions before, with 100,000 and a million occurrences, and 2 to 3.5 million after, whatever the size. The gain comes from [stopping where everything is in doubt already](../CHANGELOG.md).
- **Opening costs the whole graph**, because a session looks at every use once. It takes 4 to 6 percent more instructions than before, 188.6 instead of 177.6 billion with ten million occurrences. The times for opening in the table grew by far more than that. They are single runs on a busy Mac: measured again, opening took 1.7 to 1.9 s with a million, less than the 3.9 s of the row before.
- **The time of a save does not follow the size up to a million.** The wait for the disk is the likely reason, and that was not measured. Three saves at ten million are too few to tell.
- **Saving very many results at once is slow.** The first save after asking for all results took 209 s with a million, and wrote 186 MB for 16 MB of values. Asking took 66 s. That is one run by hand of the last phase of the command above. One more run at commit `c2f9782`, `learner learn DIRECTORY main 20 1 all` after the first 20 ticks, wrote 187 MB for 16.0 MB of values in 95 s, and asking took 15 s. Why was not measured there. A similar save, of a million results in the [saving example](../examples/saving.rs), was sampled once while it ran. It was waiting for writes to the disk, and a plain loop of writes on the same busy Mac reached only 4 to 5 MB each second. Neither the sample nor the loop was kept.

**What it costs over the number of ticks before.** A new process with 2,000 occurrences that computes three ticks and saves each. Before is v0.8 without the fix for going on after a restart. Medians of three alternating runs, but one run before with 20,000 ticks:

```sh
learner create DIRECTORY 2000
learner learn DIRECTORY main 20000 1000
learner learn DIRECTORY main 3 1
```

| Ticks before | | 20 | 200 | 2,000 | 20,000 |
|---|---|---:|---:|---:|---:|
| Open, s | before | 0.02 | 0.12 to 0.34 | 2.8 to 4.5 | 134 |
| | after | 0.01 | 0.13 | 2.4 | 18 |
| First save, ms | before | 49 | 181 | 1,739 | 7,437 |
| | after | 37 | 100 | 69 | 65 |
| Written by it to the file of evidence and results, KB | before | 95 | 647 | 5,385 | 39,297 |
| | after | 41 | 95 | 78 | 70 |
| Next saves, ms | before | 24 | 25 | 36 | 18 |
| | after | 25 | 35 | 39 | 33 |
| Most memory in use, MB | before | under 1 | 3 | 32 | 313 |
| | after | under 1 | 3 | 30 | 302 |
| Evidence and results on disk, MB | both | 0.1 | 0.7 | 7.0 | 56 |
| Learned graphs on disk, MB | both | 0.1 | 1.0 | 8.4 | 83 |

**Measured again** at commit `c2f9782`, in three runs of the last command for each column, each run three ticks later than the one before. The first save wrote 41, 95, 78 and 70 KB in the first run, as in the table, and 54 to 103 KB in the later ones. Opening took 6 to 16 ms, 31 to 38 ms, 0.35 s and 3.4 to 4.0 s, less than the table has. The first save took 24 to 47, 32 to 43, 64 to 108 and 192 to 233 ms, **which after 20,000 ticks is three times what the table has.** The next saves took 14 to 24 ms there. The whole process took 0.11, 0.46, 4.2 and 38.6 billion instructions, with 32 and 316 MB at the two larger sizes. After 20,000 ticks 56 MB of evidence and results and 83 MB of learned graphs were on disk. The rows before were not measured again: the commit they were taken at is not recorded.

- **A save costs what is new, the first one of a process too.** Before, that one wrote most of the file again.
- **Opening grows with the number of ticks.** It derived every learned graph again from the first one and the evidence. That took about 1 ms for each tick in the table, and 0.2 ms when it was measured again. Learned graphs are now read from the repository.

**Not shown:** power loss, more than 20,000 ticks, a learner that touches much of the graph, two learners in one file, a process killed while it starts a branch or tries a change, merging two courses, and a learned graph that was compacted. The rest of the graph is there to be large: the reference does not compare its values. The learner does the same whatever the size, so the large runs say nothing new about correctness.

## A trained model that learns while it reads

[`trained_learner`](../qualify/larql/examples/trained_learner/main.rs) runs TinyStories as a graph that reads one more token at each tick, and learns from every token that comes. Attention reads the keys and values of earlier ticks through delayed uses, so nothing of an earlier position runs again. LARQL computes the model's operations.

**What it learns.** The trained weights stay in the checkpoint. The graph has weights of its own on uses:

- 17 scales, one for the start and one for what each attention and feed-forward part adds to the row before the last norm. At 1 they are the model as it was trained.
- A bonus for the token that followed the last time the present one came. The learner adds this use by itself after three losses in a row above 4.

At each tick one operation compares the last scores with the token that came, [works out the slope](../qualify/larql/examples/trained_learner/gradient.rs) and proposes the edits. The next tick runs on them.

```sh
cargo run --release --locked --manifest-path qualify/larql/Cargo.toml \
    --example trained_learner -- CHECKPOINT NEW_DIRECTORY
```

`random` in place of `CHECKPOINT` makes a small model of random weights, which [a test](../qualify/larql/tests/trained_learner.rs) uses. [Another one](../qualify/larql/tests/slope.rs) compares the slope with differences of the loss, since a formula that is wrong in both the learner and its reference would agree with itself. The crate is not in the workspace, so CI does not run it.

The figures below, and what was checked on the two models, are from v0.8, which saved a session in a file beside the repository. Since then only the test with random weights ran.

| Step | Checked on the 1M and 8M models, each with 75 operations and 180 tokens |
|---|---|
| Run | The scores of the first tick are those of LARQL's own run. So are all 2,880 rows that the layers pass on, and the scores without learning at 20 lengths of the text. |
| Learn | All results, learned weights and graphs of every tick are those of a [reference](../qualify/larql/examples/trained_learner/reference.rs) of plain loops and LARQL, bit for bit. |
| Save | Each of 141 single saves wrote one tick, one graph and exactly the results that ran in it. |
| Stop | Seven processes sent themselves `SIGKILL`: one among the ticks of a save, two among its results, three between two of its graphs, and one while it opened and published what the sixth had left. The next process found what was saved and ran nothing of it again. |
| Correct the past | A token heard wrong at tick 40 was corrected at tick 80. 40 graphs were derived again and 2,684 operations ran. All was then as if it had been heard right, and the graphs had the same names. |
| Branch | One feed-forward part was silenced at tick 90, tried, compared, kept on a branch that learned on, and taken back. |
| [The four cases](../roadmap.md#goal-4-acceptance-test) | An edit that showed only at a later tick, one of two equal uses changed, a token that made the bonus eligible, and 12 stopped ticks and a refused one before the same tick went well. These ran in memory on the first 18 tokens. |

**Does it learn anything useful?** On one text yes, on the other no. Each token counts before anything was learned from it. The rates and limits were set before either text was run, and not changed. Mean loss in nats:

| Text | Tokens | Model | As trained | Learning | Lower at |
|---|---:|---|---:|---:|---:|
| Instructions for a pump, unlike what the model knows | 179 | 1M | 6.223 | 5.939 | 100 |
| | | 8M | 4.932 | 4.778 | 99 |
| A story, like what it was trained on | 193 | 1M | 3.353 | 3.419 | 91 |
| | | 8M | 2.463 | 2.469 | 105 |

The story ran through the reference alone.

**What it costs.** One run each on an M3 Max with a load between 44 and 72 from other work, so take the times as rough. Medians of the last 42 ticks:

| | 1M | 8M |
|---|---:|---:|
| One tick with learning, ms | 12.7 | 15.1 |
| Operations examined and run | 75 and 73 | 75 and 73 |
| Save, ms | 99 | 81 |
| Evidence and results in a save, bytes | 219,376 | 271,600 |
| Graph in a save, bytes | 7,848 | 7,848 |
| Open after 180 ticks, ms | 1,989 | 1,288 |
| The reference, which also keeps keys and values and learns, ms a tick | 3.3 | 6.0 |
| The whole text of 180 tokens again without learning, in a plain loop, ms | 58 | 146 |
| The same by LARQL, loading its weights, ms | 72 | 141 |

- **A tick is cheaper than running the text again, and dearer than a loop that keeps the same rows.** The engine looks at 2,900 uses in each tick, most of them for attention.
- **Opening costs more than running the text again.** Every graph is derived again, which needs the learner and so nearly every result of every tick.
- **Most of a save is the scores**, 201,028 bytes for 50,257 tokens.

**Not shown:**

- Learning in the trained weights themselves. Only scales on what they give, and one bonus, are learned.
- That it helps on other texts. There are two, and no test of significance. Which of the scales and the bonus helped was not measured apart.
- A text longer than 180 tokens. Attention in the graph looks back 179 ticks, and a longer text is refused.
- That it would notice a mistake of the engine. An [independent review](https://github.com/chrishayuk/knotrail/pull/96) repeated the counts and found no wrong result. But of four mistakes that it planted in the engine, these steps noticed one. Two of the others were in what is in doubt after a restart. Each tick brings a new token and changes a weight, so 73 of 75 operations run anyway. The tests of the engine notice these two.
- That each step goes downhill. A step that goes uphill in both the learner and its reference passes all of this. Only the slope is tested by itself, at one point.
- A process killed between the evidence and its first graph, or inside a commit of the database.
- Power loss and larger models. The reference takes the model's operations and the names of occurrences from the same code as the graph.

To compare builds, copy each `grid` executable aside and pass them together, as in `python3 scripts/benchmark.py ./before ./after --repeat 15`.
