# Change one connection and restore its history

Use `cargo build --locked -p knotrail-cli` from the repository root. In a fresh scratch directory the following POSIX shell walkthrough uses Python only to extract the root strings printed by the CLI.

```sh
tool=$PWD/target/debug/knotrail
work=$(mktemp -d)
cd "$work"
root() { python3 -c 'import json,sys; print(json.load(sys.stdin)["root"])'; }
base=$("$tool" demo grid.ktr | root)
"$tool" verify grid.ktr "$base"
"$tool" publish grid.db grid.ktr genesis
query='MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
"$tool" query grid.ktr 4 "$query"
child=$("$tool" repoint grid.ktr "$base" 1 1 5 edited.ktr | root)
"$tool" query edited.ktr 4 "$query"
"$tool" publish grid.db edited.ktr "$base"
"$tool" audit grid.db "$child" 2
"$tool" restore grid.db "$base" original.ktr
cmp grid.ktr original.ktr
"$tool" view edited.ktr edited.html
```

Generator 1 has three uses. Repointing zero-based slot 1 changes the ordered result from 4, 4, 5 to 4, 5, 5. The other two slots keep their targets. The child names its parent and has a different root. A second attempt to publish with the old parent fails. Compare the original bytes after restoration even when both queries happen to yield the same aggregate count.

## Reference

| Command | Result |
|---|---|
| `demo FILE` | Create a deterministic fixture with 12 nodes and 16 uses |
| `inspect FILE` | Check structure and compute its root |
| `verify FILE ROOT` | Also require the expected SHA-256 from a trusted source |
| `query FILE VISITS PATTERN` | Inspect one [bounded pattern](query-planning.md), with the observed root and visit count |
| `view FILE OUTPUT.html` | Write an interactive copy of the data for local viewing |
| `repoint FILE ROOT SOURCE SLOT TARGET NEW_FILE` | Produce a new complete graph with one target changed |
| `publish DATABASE FILE PARENT` | Compare the expected head and append a snapshot. Use genesis only on an empty journal |
| `audit DATABASE HEAD STEPS` | Verify the pinned head and the entire chain within the revision limit |
| `restore DATABASE ROOT NEW_FILE` | Verify and copy a single immutable revision |

Results are JSON on stdout. IDs and node values use decimal strings to preserve 64-bit precision in JavaScript. Errors use stderr and exit code 1. Only publish opens a writable SQLite connection. Use a private dedicated journal. Other output paths must be new. Discard incomplete files after failed writes. A computed root describes observed bytes. Verify independently pinned roots before relying on content and compare the returned root on each use.

The CLI caps snapshots at 64 MiB and queries at 100,000 visits. The HTML viewer accepts 1–512 nodes and at most 4,096 uses. It embeds all displayed data in one file, so keep that file as private as the input. There is no network service. The visual overview may group parallel connections. Inspect the slots for their separate identities.
