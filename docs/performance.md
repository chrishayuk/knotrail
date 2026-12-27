# Measuring the grid

```sh
cargo build --release --locked -p knotrail --all-features --example grid
python3 scripts/benchmark.py --repeat 15
```

The [grid](../examples/grid.rs) has two outgoing slots per node, a shared destination and two complete publications. A fresh process per size builds an original, edits a target, commits, closes, reopens, audits, checks an unaffected route and repeats a two-hop read from the same start 10,000 times. Every read emits six ordered contributions including their weight bits. The test checks the query projection too.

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

Experimental. The [isolated example](../examples/isolated.rs) builds blocks of ten operations that do not touch each other. A change can reach the ten in its block, and an observation also the ten that were observed a tick earlier.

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

Experimental. The [trials example](../examples/trials.rs) replaces the first of ten operations that read each other, looks at every value that differs, and takes all of it back. It does so at 200 places.

```sh
cargo run --release --locked -p knotrail --example trials --features compute -- 1000000
```

| Operations in the graph | Ran again | Changes undone | Median trial, ms | The same for good, ms |
|---:|---:|---:|---:|---:|
| 10,000 | 9 | 31 | 0.065 | 0.050 |
| 100,000 | 9 | 31 | 0.073 | 0.055 |
| 1,000,000 | 9 | 31 | 0.078 | 0.058 |

Each time is the median of three processes, on an M3 Max that was busy with other work. Single processes ranged from 0.057 to 0.109 ms, without an order by size. The counts are exact. So a trial costs what the change reaches, whatever the size of the graph. The first tick, which computes everything, took 0.04, 0.43 and 5.1 s.

## Waiting and learning

Experimental. The [rates example](../examples/rates.rs) takes a number of occurrences and ticks. Occurrences form chains of ten. In the first half every chain waits for an observation. In the second half one operation changes a weight at every tick.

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

## Saving a session

Experimental. The [saving example](../examples/saving.rs) takes a number of occurrences and ticks. Each tick changes one occurrence. After a first save, the session is saved again after each of 50 more ticks.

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

## A learner that is stopped and goes on

Experimental. The [learner](../qualify/src/bin/learner/main.rs) predicts a number from eight named sensors. Every error moves its weights, and where errors stay large it adds an input to the graph. It has no files of its own. This runs it in several processes at one size and compares every tick and every graph with the same learner on ordinary vectors, bit for bit:

```sh
cargo run --release --locked -p knotrail-qualify --bin learner -- measure NEW_DIRECTORY 1000000 20
```

The second process, which starts where the first one ended. Each tick is saved, so 20 ticks are 20 saves, or 3 with ten million occurrences. The learner touches about 25 of them at each tick. Medians of one run on a busy Mac:

| Occurrences | 10,000 | 100,000 | 1,000,000 | 10,000,000 |
|---|---:|---:|---:|---:|
| Open, s | 0.07 | 0.25 | 4.0 | 71 |
| One tick, ms | 13 | 144 | 2,235 | 32,000 to 61,000 |
| One tick, once all results of the last one were asked for, ms | 1.3 | 7.9 | 145 | not run |
| Save, ms | 23 | 21 | 23 | 57 |
| Evidence and results written by a save, bytes | 720 | 720 | 720 | 624 |
| Graph written by a save, bytes | 1,912 | 2,760 | 7,128 | 6,280 |
| First graph on disk, MB | 1.1 | 10.6 | 107 | 1,077 |
| Everything since then on disk, KB, after 40 ticks or 6 | 307 | 389 | 578 | 127 |
| Most memory in use, MB | 5 | 53 | 536 | 5,396 |

- **A save costs what is new.** Its bytes follow the change, and a little the depth of the graph. Its time does not follow the size up to a million occurrences. The three saves at ten million are too few to tell. The evidence and each new graph are written one after the other. Twenty ticks in one save took 124 ms with a million occurrences.
- **Opening costs the whole graph**, because a session looks at every use once.
- **A tick costs the whole graph too, and should not.** After a restart nothing is computed until it is asked for, and each tick marks everything that never was asked for again. The count of results put in doubt is the number of occurrences. Asking for all of them once took 37 s with a million occurrences, and saving them 96 s and 186 MB. After that a tick puts 25 in doubt, but still takes longer in a larger graph.

A [test](../qualify/tests/learner.rs) does this at 2,000 occurrences and kills processes with `SIGKILL` while they save, some before the evidence is there and some between two graphs. The next one goes on from the last complete save and publishes the graphs that were missing.

**Not shown:** power loss, more than about a hundred ticks, a learner that touches much of the graph, two learners in one file, and a learned graph that was compacted. The result of the learner is the same whatever the size, so the large runs say nothing new about correctness. A course that starts from an earlier tick is kept as evidence only, because a branch of a `Repository` can only start at the end of another one.

To compare builds, copy each `grid` executable aside and pass them together, as in `python3 scripts/benchmark.py ./before ./after --repeat 15`.
