# Knotrail Workbench

A native macOS 14+ SwiftUI graph explorer. Build from the repository root on a Mac with Xcode, stable Rust and a C compiler.

```sh
workbench/build.sh
open "target/Knotrail Workbench.app"
```

The script builds a static Rust library, runs the Swift integration test, builds the app and applies a local ad hoc signature. It creates no service or network listener. Use the app locally on the build machine. Distribution signing and notarisation are outside this preview.

## Follow one use

1. Start with **Power grid**. Generator 1 has two parallel connections to Switch 4. The inspector preserves their separate slot, port, multiplier and origin.
2. Press **⌘Return**. The Rust query returns 4, 4, 5 in four visits. Set the visit limit to three and retry to see a typed limit refusal. Restore the previous limit. **⌘D** saves the query text in local preferences.
3. Select **Trace two hops** to see nine direct and second-hop contributions. The weight is the ordered product with factor 1. Tracing permits edge reuse. Pattern matching uses edge uniqueness within a path.
4. Select **Repoint** on slot 1 and enter 5. Apply, then run the query again. The result becomes 4, 5, 5. Click the comparison control beside the older revision to see the changed use. Select that revision to recover its original behaviour.
5. **⌘S** writes one new snapshot. **⌘O** opens one. **⇧⌘O** opens a trusted local SQLite journal read-only after checking the entire chain against its observed head. Verify an independent expected root with the CLI when origin or rollback matters.

Opening a graph or loading the example replaces the window's in-memory timeline. Save important edits to fresh files first. Editing is available at the tip only. The app never writes back to an opened journal. A saved snapshot contains a parent digest. It does not contain all previous snapshots.

## Boundary

Swift owns controls, document selection, display filters, positions, gestures and drawing. The [Rust adapter](bridge/src/lib.rs) owns graph admission, topological layers, incoming and outgoing uses, queries, traversal, revision changes, comparisons and persistence. The Swift actor serialises calls through a [small C ABI](Interop/knotrail.h). A session owns all live bytes. Replies are copied JSON display data, each returned allocation released exactly once. No HTTP, IPC, WebKit, command line subprocess or client-side query evaluator is involved. The CLI's separate HTML export remains available as a portable read-only report.

The desktop adapter accepts 1–512 occurrences, 4,096 directed uses, 512 KiB per snapshot and 64 revisions. Query visits are bounded at 100,000. Traces refuse after 4,096 contributions. The Rust counter measures the request handler before encoding the reply, excluding rendering. It does not measure RSS or cache activity. Snapshot reads revalidate the bytes. The bridge currently serialises full node projections and uses full snapshot edits. Treat it as a small-graph tool. Model loading, QLM session decoding, numerical inference, mutable database history and full Cypher support are outside this preview.
