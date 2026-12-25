# Knotrail

**An embedded computational graph engine in Rust.** Use it offline from a Rust application, the command line or a native Mac app. All three run the engine in process.

Two wires can connect the same components and still be independently editable. Knotrail keeps both wires, their order, their weights and their origins. Walk a graph in memory, save an immutable snapshot, change one connection and read either revision later.

[Getting started](docs/getting-started.md) · [CLI](docs/cli.md) · [File formats](docs/storage-format.md) · [Workbench](workbench/README.md) · [Engineering guide](docs/README.md) · [Roadmap](roadmap.md) · [Contributing](CONTRIBUTING.md)

## Try it

Use current stable Rust, Git and a C compiler for bundled SQLite. Start in an empty parent directory.

```sh
git clone --branch v0.1.0 https://github.com/chrishayuk/knotrail.git
cd knotrail
cargo build --locked -p knotrail-cli
target/debug/knotrail demo grid.ktr
target/debug/knotrail query grid.ktr 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
target/debug/knotrail view grid.ktr grid.html
```

Open **grid.html** in a browser to use the CLI’s portable read-only inspector. It contains the graph, needs no server and makes no network requests. Select **Generator #1**. The query returns `["4","4","5"]` because two different outputs feed Switch 4. Lower the visit budget from four to three and the query refuses without returning a partial result.

[Edit the middle connection, publish it and restore the original →](docs/cli.md)

## Knotrail Workbench for macOS

[Build the native SwiftUI app](workbench/README.md) to trace a computation, query the graph, change one connection and compare revisions. The app links Rust in process. It opens snapshots and trusted local journals without a server.

## Embed it

Add the library to an existing Rust project with a pinned source dependency.

```toml
[dependencies]
knotrail = { git = "https://github.com/chrishayuk/knotrail.git", tag = "v0.1.0" }
```

The library has **no default dependencies**. Callers supply a row reader and an observer. The reader can borrow a resident adjacency list or a validated snapshot. The observer decides how to retain or combine contributions.

| Crate or feature | Purpose |
|---|---|
| `knotrail` | Ordered, fallible one- and two-hop expansion with per-use witnesses |
| `snapshot` | Validated immutable bytes, exact ID lookup and inverse adjacency |
| `query` | Read-only bounded pattern inspection through a Rust plan or a small Cypher subset |
| `sqlite` | Atomic publication, explicit predecessor checks and linear history audits |
| `knotrail-cli` | Local commands and an offline HTML inspector |

Run `cargo run --locked -p knotrail --example circuit` for a dependency-free circuit, or see the [persistent grid](examples/grid.rs). Generate API documentation with `cargo doc --locked --all-features -p knotrail --no-deps --open`.

## Status

**v0.1.0 is an engineering preview.** The API and experimental bytes can change. The journal stores full snapshots. Recovery after process interruption has tests. Device failure, untrusted SQLite files, distributed execution and general query language compatibility remain outside the current guarantees. Consumers supply domain operations, learning and model formats. Knotrail owns the [generic graph infrastructure](roadmap.md#who-owns-what).

Knotrail grew out of QLM's working graph and storage experiments. This workspace builds independently. Licensed under [Apache-2.0](LICENSE).
