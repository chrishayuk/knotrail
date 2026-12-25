# Knotrail CLI

Local inspection, bounded pattern queries and reversible edits for [Knotrail](https://github.com/chrishayuk/knotrail) computational graphs.

```sh
cargo install --git https://github.com/chrishayuk/knotrail.git --tag v0.1.0 --locked knotrail-cli
knotrail demo grid.ktr
knotrail query grid.ktr 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
knotrail view grid.ktr grid.html
```

Open grid.html in a browser to explore the offline inspector. The HTML contains the graph projection, including all node and edge values and needs no server. Use `knotrail --help` for commands and the [revision tutorial](https://github.com/chrishayuk/knotrail/blob/main/docs/cli.md) for publication, audit and recovery. This preview uses an experimental storage profile. Keep an independent root pin and use private, dedicated journal files.
