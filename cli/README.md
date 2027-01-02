# Knotrail CLI

Local inspection, bounded pattern queries and reversible edits for [Knotrail](https://github.com/chrishayuk/knotrail) computational graphs.

```sh
cargo install --locked knotrail-cli
knotrail demo grid.db
knotrail query grid.db main 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
knotrail view grid.db main grid.html
```

Available, and can change with a minor release: run a graph that waits for missing inputs, survives restarts and adds a connection to itself when a delivery falls short.

```sh
knotrail live demo shop
knotrail live observe shop ada=1 price=2.5
knotrail live observe shop grace=1
```

The payment waits after the first observation and completes after the second. Describe your own graph in JSON with `knotrail live start`. See the [walkthrough](https://github.com/chrishayuk/knotrail/blob/main/docs/cli.md#run-a-graph-that-waits-and-changes).

Open grid.html in a browser to explore the offline inspector. The HTML contains the graph projection, including all node and edge values and needs no server. Use `knotrail --help` for commands and the [revision tutorial](https://github.com/chrishayuk/knotrail/blob/main/docs/cli.md) for branches, earlier commits and audits. The storage format is experimental. Keep the commit that you rely on in a trusted place.
