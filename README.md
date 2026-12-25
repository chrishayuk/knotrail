# Knotrail

**An embedded computational graph engine in Rust.** Use it offline from a Rust application, the command line or a native Mac app. All three run the engine in process.

Two wires can connect the same components and still be independently editable. Knotrail keeps both wires, their order, their weights and their origins. Walk a graph in memory, save an immutable snapshot, change one connection and read either revision later.

[Getting started](docs/getting-started.md) · [CLI](docs/cli.md) · [File formats](docs/storage-format.md) · [Workbench](workbench/README.md) · [Incremental execution](docs/compute.md) · [Engineering guide](docs/README.md) · [Roadmap](roadmap.md) · [Contributing](CONTRIBUTING.md)

## Meet Knotrail in a minute

**Change the line from East to Town. Which stations need to run again?**

```mermaid
flowchart LR
    N[North · 100] -->|0.9| E[East · 90]
    R[Reserve · 60] -. standby .-> E
    S[South · 80] -->|0.9| W[West · 72]
    E -->|0.8 to 0.9| T[Town · 138.6]
    W -->|0.8| T
    style T fill:#ffcf76,color:#111,stroke:#ad6100
    linkStyle 3 stroke:#ad6100,stroke-width:3px
```

Only Town runs again. Its input from East increases by 9 and its total rises from 129.6 to 138.6. Now drop North to 10. East opens its reserve line and Town gets 92.7. West keeps its earlier result.

Run `cargo run --locked -p knotrail --example incremental --all-features` from this checkout or open **Learn → Grid operations** in a locally built Workbench. This six-node tutorial uses experimental execution. The released CLI demo below uses twelve nodes to teach parallel connections.

[Explore the operations](docs/operations/README.md) · [Try the cookbook](docs/cookbook.md)

## Try it

Use current stable Rust, Git and a C compiler for bundled SQLite. Start in an empty parent directory.

```sh
git clone --branch v0.2.1 https://github.com/chrishayuk/knotrail.git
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

Add the library to an existing Rust project. `cargo install --locked knotrail-cli` installs the command line tool.

```toml
[dependencies]
knotrail = "0.2"
```

The library has **no default dependencies**. Callers supply a row reader and an observer. The reader can borrow a resident adjacency list or a validated snapshot. The observer decides how to retain or combine contributions.

| Crate or feature | Purpose |
|---|---|
| `knotrail` | Ordered, fallible one- and two-hop expansion with per-use witnesses |
| `snapshot` | Validated immutable bytes, exact ID lookup and inverse adjacency |
| `query` | Read-only bounded pattern inspection through a Rust plan or a small Cypher subset |
| `sqlite` | Atomic publication, explicit predecessor checks and linear history audits |
| `knotrail-cli` | Local commands and an offline HTML inspector |
| `ordered2` (experimental) | Incremental commits, branches, merges, diffs, typed properties and stable edge identities |
| `compute` (experimental) | Runs your operations over a graph and recomputes only what a change can reach |

Run `cargo run --locked -p knotrail --example circuit` for a dependency-free circuit, or see the [persistent grid](examples/grid.rs). Generate API documentation with `cargo doc --locked --all-features -p knotrail --no-deps --open`.

## Experimental: versioned graphs that compute

These features are off by default. Their API and stored bytes will change, so do not keep data in them that must survive an upgrade.

[**ordered2**](docs/ordered2.md) stores only what a commit changed. A one-edge revision of a million-node graph takes about 0.12 ms without a full disk flush, or 4.6 ms with one. Branch a graph, change both sides, compare them, merge compatible changes and read any past state.

[**compute**](docs/compute.md) runs operations that you supply. Change a weight, add an observation or replace a result, and only affected operations run. Operations can choose their inputs while running. Results can be computed on demand, and a saved session continues in a new process. On `main`, operations can also [edit the graph](docs/compute.md#operations-that-edit-the-graph) as they learn.

```sh
cargo run --locked -p knotrail --example branches --all-features -- 1000
cargo run --locked -p knotrail --example incremental --all-features
```

The second example is a small [power grid](examples/incremental.rs) that opens a reserve line when supply runs short, then resumes after a restart without rerunning anything.

## Status

**v0.2.1 is an engineering preview.** The API and experimental bytes can change. The supported journal stores full snapshots. Recovery after process interruption has tests. Device failure, untrusted SQLite files, distributed execution and general query language compatibility remain outside the current guarantees. Consumers supply domain operations, learning and model formats. Knotrail owns the [generic graph infrastructure](roadmap.md#who-owns-what).

Knotrail grew out of QLM's working graph and storage experiments. This workspace builds independently. Licensed under [Apache-2.0](LICENSE).
