# Knotrail

**An embedded computational graph engine in Rust.** Use it offline from a Rust application, the command line or a native Mac app. All three run the engine in process.

Two wires can connect the same components and still be independently editable. Knotrail keeps both wires, their order, their weights and their origins. Walk a graph in memory, publish it as a commit, change one connection and read either revision later.

[Getting started](docs/getting-started.md) · [CLI](docs/cli.md) · [File formats](docs/storage-format.md) · [Workbench](workbench/README.md) · [Incremental execution](docs/compute.md) · [Engineering guide](docs/README.md) · [Roadmap](roadmap.md) · [Contributing](CONTRIBUTING.md)

[Knotrail Learn](crates/knotrail-learn/README.md) is an optional, separately versioned Rust crate for controlled learning experiments and behavioural comparisons.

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

Run `cargo run --locked -p knotrail --example incremental --all-features` from this checkout or open **Learn → Grid operations** in [Workbench](workbench/README.md#get-the-app), which you can download for macOS. This six-node tutorial uses the `compute` feature. The released CLI demo below uses twelve nodes to teach parallel connections.

[Explore the operations](docs/operations/README.md) · [Try the cookbook](docs/cookbook.md)

## Try it

Use current stable Rust, Git and a C compiler for bundled SQLite. Start in an empty parent directory.

```sh
git clone --branch v0.11.1 https://github.com/chrishayuk/knotrail.git
cd knotrail
cargo build --locked -p knotrail-cli
target/debug/knotrail demo grid.db
target/debug/knotrail query grid.db main 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
target/debug/knotrail view grid.db main grid.html
```

Open **grid.html** in a browser to use the CLI’s portable read-only inspector. It contains the graph, needs no server and makes no network requests. Select **Generator #1**. The query returns `["4","4","5"]` because two different outputs feed Switch 4. Lower the visit budget from four to three and the query refuses without returning a partial result.

[Edit the middle connection and ask the graph as it was before →](docs/cli.md)

## Knotrail Workbench for macOS

[Build the native SwiftUI app](workbench/README.md) to trace a computation, query the graph, change one connection and compare commits. The app links Rust in process and opens repositories without a server.

## Embed it

Add the library to an existing Rust project. `cargo install --locked knotrail-cli` installs the command line tool.

```toml
[dependencies]
knotrail = "0.11"
```

The library has **no default dependencies**. Callers supply a row reader and an observer. The reader can borrow a resident adjacency list or the rows of a stored graph. The observer decides how to retain or combine contributions.

| Crate or feature | Purpose |
|---|---|
| `knotrail` | Ordered, fallible one- and two-hop expansion with per-use witnesses |
| `linked` | Uses of every node, by owner in slot order and by target in order of arrival, changed, undone and renumbered together. No feature needed |
| `attributes` | Values of nodes and the holders of a value, changed, undone and renumbered together. No feature needed |
| `identity` | Ids for nodes that are never given again, whatever number the node has. No feature needed |
| `undo` | Edits in place that are taken back unless all succeed. No feature needed |
| `walk` | What some nodes reach, in one of three orders, charged step by step. No feature needed |
| `chain` | Nodes in the order of their links, or why they are not in one line. No feature needed |
| `compact` | Which of the newest nodes to keep, and their new numbers. No feature needed |
| `rows` | One row of values per owner, in one array. No feature needed |
| `postings` | Owners of a value, with values in order of arrival. No feature needed |
| `names` | Numbers for names, and whether they still mean the same. No feature needed |
| `acyclic` | Whether planned dependencies would close a cycle, charged step by step. No feature needed |
| `digest` | `pin`, which names content by its SHA-256. The features below that store graphs bring it along |
| `query` | Read-only bounded patterns through a Rust plan or a small Cypher subset, on `ordered2` graphs |
| `sqlite` | Files. `ordered2::Repository` with branches, and with `compute` also `Sessions`, which saves sessions in the repository of their graphs. Needs a C compiler |
| `dense` | An experiment: stored graphs [in fewer bytes](docs/compact-storage.md), with every identity unchanged. Other builds cannot open a repository that was made compact |
| `knotrail-cli` | Local commands that query, show, compare, change and audit the graphs of an `ordered2` repository, an offline HTML inspector and live graphs, whose directory has an experimental format |
| `knotrail-convert` | Turns ordered1 snapshots and journals, and repositories of v0.4 to v0.8, into new repositories. Not on crates.io, and built [on its own](docs/cli.md#files-of-earlier-versions) |
| `ordered2` | Incremental commits, branches, merges, diffs, typed properties and stable edge identities. The format on disk is experimental |
| `compute` | Runs your operations over a graph and recomputes only what a change can reach. Includes `substitution`, which replaces part of a graph with evidence |

The parts that need no feature are structures for an application with a graph of its own. All of them are available. Some are settled, and a minor release before 1.0 can change the others. See [what you can count on](docs/adopting.md#replace-your-own-graph-structures).

Run `cargo run --locked -p knotrail --example circuit` for a dependency-free circuit, or see the [branches example](examples/branches.rs) for a graph in a repository. Generate API documentation with `cargo doc --locked --all-features -p knotrail --no-deps --open`.

## Versioned graphs that compute

The graph engine, incremental computation, persistent sessions, checkpoints and recovery are available. The features are off by default. **Knotrail is pre-1.0. The on-disk format may change between releases. Keep backups of important work and consult the [migration guide](docs/cli.md#files-of-earlier-versions) before upgrading.** The API can change too. See [what you can count on](docs/adopting.md#replace-your-own-graph-structures).

[**ordered2**](docs/ordered2.md) stores only what a commit changed. A one-edge revision of a million-node graph takes about 0.12 ms without a full disk flush, or 4.6 ms with one. Branch a graph, change both sides, compare them, merge compatible changes and read any past state. The command line tool [shows what a repository holds](docs/cli.md#commands).

[**compute**](docs/compute.md) runs operations that you supply. Change a weight, add an observation or replace a result, and only affected operations run. Operations can choose their inputs while running. Results can be computed on demand, and a saved session continues in a new process. Four more things set it apart:

- **It notices what was looked at.** A result stays if only [inputs that its operation never looked at](docs/compute.md#inputs-that-were-not-looked-at) change. [Try any change](docs/compute.md#trying-a-change), see every value that would differ, and take it back.
- **It waits.** An operation can be [pending](docs/compute.md#operations-that-wait) until a price, an approval or a connection turns up, even after a restart. One arrival then completes it and everything that waited for it.
- **It can be replaced piece by piece.** [Swap part of a graph](docs/substitution.md) for something smaller or cheaper. Both versions run on the same observations, and the evidence is kept with the change. If a later observation shows a difference, take the replacement back without losing newer work.
- **It changes itself.** Operations can [edit the graph](docs/compute.md#operations-that-edit-the-graph) that later steps run on. Correct an old observation and the graphs that followed from it are derived again.

Try both without writing code. Each command is a separate process:

```sh
knotrail live demo shop
knotrail live observe shop ada=1 price=2.5   # payment waits for one more approval
knotrail live observe shop grace=1           # approval and payment complete
knotrail live withdraw shop 1 grace          # payment waits again
```

[Follow the whole story, or run your own plan →](docs/cli.md#run-a-graph-that-waits-and-changes) In Workbench, choose **Learn → Waiting and changing** to watch it, or **Run → Live Graph…** to run it yourself. In Rust:

```sh
cargo run --locked -p knotrail --example branches --all-features -- 1000
cargo run --locked -p knotrail --example incremental --all-features
cargo run --locked -p knotrail --example audit --all-features
cargo run --locked -p knotrail --example approvals --all-features
cargo run --locked -p knotrail --example supply_chain --all-features
cargo run --locked -p knotrail --example vote --all-features
cargo run --locked -p knotrail --example substitute --all-features
```

The [power grid](examples/incremental.rs) opens a reserve line when supply runs short, then resumes after a restart without rerunning anything. The [audit](examples/audit.rs) changes a computation without changing its answer, and only the operation that cares about the reason runs. The [order](examples/approvals.rs) waits for a price and two of three approvals. The [price list](examples/budgets.rs) limits how much work a change may take and can be stopped at any time. The [supply chain](examples/supply_chain.rs) signs a second supplier because of a report that later turns out to be wrong. The [vote](examples/vote.rs) asks what would change without one voice, and with other trust. The [spreadsheet](examples/substitute.rs) replaces two cells by one and finds out later what that one forgot.

### Bring a model in

[Importers](docs/importing.md) turn files in other formats into graphs and leave the weights where they are. The first one reads VINDEX3. It is available in this repository only, is not published, and can change before 1.0. An import tells you whether you got a list of arrays or a computation that can run. Most model files today are only the former.

## Status

**Knotrail is before 1.0.** The API can change, and the format on disk is experimental. One independent application, QLM, uses the ordered traversal and most of the structures that need no feature. Stored graphs, `compute` and `substitution` have so far been used only in tests, examples and experiments. The [acceptance register](docs/acceptance.md) says so for each capability. Recovery after process interruption has tests. Device failure, untrusted SQLite files, distributed execution and general query language compatibility remain outside the current guarantees. Consumers supply domain operations, learning and model formats. Knotrail owns the [generic graph infrastructure](roadmap.md#who-owns-what).

Knotrail grew out of QLM's working graph and storage experiments. This workspace builds independently. Licensed under [Apache-2.0](LICENSE).
