# Measuring the grid

```sh
cargo build --release --locked -p knotrail --all-features --example grid
python3 scripts/benchmark.py
```

The [grid](../examples/grid.rs) has two outgoing slots per node, a shared destination and two complete publications. A fresh process per size builds an original, edits a target, commits, closes, reopens, audits, checks an unaffected route and repeats a two-hop read from the same start 10,000 times. Every read emits six ordered contributions including their weight bits. The test checks the query projection too.

One development run on shared macOS arm64 hardware with Rust 1.98, release mode and bundled SQLite produced these figures. Times are wall milliseconds. Size columns are bytes.

| Nodes | Snapshot | SQLite main file | Peak RSS | Construct | Revise | Reopen | 10,000 walks |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 196,076 | 405,504 | 5,455,872 | 0.37 | 6.17 | 3.25 | 9.10 |
| 10,000 | 1,960,076 | 3,936,256 | 21,692,416 | 3.18 | 52.58 | 29.16 | 9.95 |
| 100,000 | 19,600,076 | 39,251,968 | 122,011,648 | 34.75 | 496.04 | 281.05 | 6.00 |

Construct includes generating and encoding rows. Revise includes full reconstruction, verification and synchronous transaction commit. Reopen includes reading and checking the tip and admitting the borrowed view. Audit and the historical read occur separately. Repeated walks include result vector allocation and exclude admission. Peak RSS includes the writer, reader, database and multiple retained snapshots. File lengths exclude transient journals and filesystem allocation overhead.

This is a workload description and a smoke test. The host was busy, the query was fixed and cache state was uncontrolled. The smallest measured walk time occurred at the largest size. Repeat before making performance decisions. The full revision and validation costs grow with total state even for one changed slot. There is no inference throughput or general discovery claim.
