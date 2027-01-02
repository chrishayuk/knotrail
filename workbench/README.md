# Knotrail Workbench

A native graph explorer for macOS 14 or later, on Apple silicon and Intel.

## Inspect a learning history

Choose **Research → Learning Lab** in the sidebar or menu bar. The lab opens in its own window. Choose **Explore Sample** for an illustrative sorting experiment or **Import Recording…** for a consumer's JSON file. A failed import leaves the current recording in place.

1. Select **Preserve ties**. Step from the baseline to R1, R2 and R3 to see acquisition, loss and recovery. Select any earlier revision to inspect its decision and evidence. Clear **Changed only** to see the example that passed throughout.
2. Compare all transitions with the endpoints. The first and last results hide one gain and one loss of the same capability. The figures at the top cover the whole recording. The change under the selected revision covers only the selected panel.
3. Choose **Interference Explorer**. Select a proposal, then select Gain or Loss on the canvas to highlight the corresponding observation. Search by proposal or shared address. Paired observations are separate evidence. A shared address alone cannot explain a loss on another panel.

The lab reads a local recording without running the producer, changing a repository or publishing a revision. See the [recording format](LearningLab.md) to export results from another application.

## Get the app

Download **Knotrail-Workbench-*version*-macos.zip** from the [latest release](https://github.com/chrishayuk/knotrail/releases/latest) that has it, unpack it and move the app to Applications. Neither Xcode nor Rust is needed.

The app is not signed with an Apple developer account or notarised, so macOS refuses the first launch. If you trust the download, choose **Open Anyway** under **System Settings → Privacy & Security**. The release page gives the archive's SHA-256. You can also [build it yourself](#build-it).

## Predict the next step

Choose **Learn → Grid operations** in the sidebar. The recording plays locally and leaves the current document untouched. Select East to see its ordered inputs, then use **Next** to change the weight. Select Town. Its output rose by 9 even though East did no work.

Advance to **Fail North**. Why is Town pending? **Demand Town** reveals the reserve line and the unchanged West hub. Choose **Reopen** to compare a second zero-run step with a complete answer. **Correct the past** shows five calls spread over two ticks. Compare **Merge edits** with **Restore original**. Reset returns to the beginning of the recording.

Choose **Query original grid…** for a live Rust query in a separate engine. Try two hops with three visits and then two. Switch to Reverse to see who supplies Town. This always reads the initial graph, regardless of the selected recording step.

For free-form queries, open `workbench/Fixtures/supply.db` with **⌘O** and follow [Traverse](../docs/operations/traverse.md). The six visible stations and five supply lines are an inspection view. Use the [Rust example](../examples/incremental.rs) to run the full session.

## Watch a payment wait

Choose **Learn → Waiting and changing**. A dashed card with an hourglass is waiting. Select one to see where its waiting starts. An orange outline marks an operation that ran in this step, and a purple line is a connection that the graph added to itself.

Before **Grace approves**, predict how many operations one approval completes. Before **Correct the past**, predict what happens to the purple line. The recording comes from eight separate CLI commands, shown under the diagram. Copy them to repeat the session. It leaves the current document untouched.

## Run a graph yourself

Choose **Run → Live Graph…** (**⇧⌘L**), then **Create the Shop…** and name a new directory.

1. Type 1 for ada, 3 for delivery and 4 for backup, and run tick 0. Select payment to see what it waits for.
2. Run tick 1 with nothing typed. Why is stock 7 now? The purple line is a connection that the graph added to itself.
3. Go back to tick 0 and correct delivery to 12. The line disappears, because the buyer never had a reason to act.
4. Enter 1 under **Most operations per change** and run another tick. The refusal changes nothing.
5. **Try Another Plan…** runs a plan on everything observed so far, lists what would change and saves nothing. **Follow This Plan** then makes it real.
6. **Compare with a Run from Nothing** works everything out again and compares it with what is shown.

The line at the bottom is the same command for a terminal. The window runs the CLI's own code on the same directory, so you can take turns between the two. Up to 120 operations appear as cards, more as a list. This is available, and can change with a minor release, and the directory format will change.

## Same answer, different reason

Choose **Learn → Same answer, different reason**. Bill and audit read the same total. Before **Swap the operands**, predict which of them runs. A green outline marks a result that was kept although something behind it changed. This too is a recording of CLI commands.

## Build it

Build from the repository root on a Mac with Xcode, stable Rust and a C compiler.

```sh
workbench/build.sh
open "target/Knotrail Workbench.app"
```

The script builds a static Rust library, runs the Swift integration test, builds the app and applies a local ad hoc signature. It creates no service or network listener. `workbench/package.sh` packs an app for both processors for download. It needs both Rust targets, `aarch64-apple-darwin` and `x86_64-apple-darwin`, and refuses to pack an app that names a directory of the build machine.

## Follow one use

1. Start with **Power grid**. Generator 1 has two parallel connections to Switch 4. The inspector preserves their separate slot, port, multiplier and origin.
2. Press **⌘Return**. The Rust query returns 4, 4, 5 in four visits. Set the visit limit to three and retry to see the refusal. Restore the previous limit. **⌘D** saves the query text in local preferences.
3. Select **Trace two hops** to see nine direct and second-hop contributions. The weight is the ordered product with factor 1. Tracing permits edge reuse. Pattern matching uses edge uniqueness within a path.
4. Select **Repoint** on slot 1 and enter 5. Apply, then run the query again. The result becomes 4, 5, 5. Click the comparison control beside the older commit to see the changed use. Select that commit to recover its original behaviour.
5. **⌘S** writes everything to a new repository, also when an earlier commit is selected. **⌘O** opens a repository at its branch main, or at the only one it has. If there are several, choose another under **Branches**. A commit does not say who published it, so compare it with one that you kept elsewhere when that matters.

Opening a repository, another branch or the example replaces the window's in-memory timeline, and edits that were not saved are lost. Editing is available at the latest commit only. The app never publishes to a repository that it opened. A saved one is a copy of it with all branches and the new commits. If the branch has moved since it was opened, saving edits is refused. **A save that fails midway, for example on a full disk, can leave an incomplete copy under the new name.** The repository that was opened stays as it was. Delete the copy with its packs and save again, or save under another name.

The snapshots (`.ktr`) and journals of version 0.8 and before are refused. [Turn them into repositories](../docs/cli.md#files-of-earlier-versions) first.

## Boundary

Swift owns controls, document selection, display filters, positions, gestures and drawing. The [Rust adapter](bridge/src/lib.rs) owns graph admission, topological layers, incoming and outgoing uses, queries, traversal, revision changes, comparisons and persistence. The Swift actor serialises calls through a [small C ABI](Interop/knotrail.h). A session holds the commits it shows in memory. Graphs, uses and query answers have the same shape as in the [output of the CLI](../docs/cli.md#output-and-failures). A [live graph](../cli/src/live/mod.rs) is read from its directory for every command. Replies are copied JSON display data, each returned allocation released exactly once. No HTTP, IPC, WebKit, command line subprocess or client-side query evaluator is involved. The CLI's separate HTML export remains available as a portable read-only report.

The desktop adapter accepts 1–512 occurrences, 4,096 directed uses, 64 MiB of commits and 64 commits of a branch. Query visits are bounded at 100,000. Traces refuse after 4,096 contributions. The Rust counter measures the request handler before encoding the reply, excluding rendering. It does not measure RSS or cache activity. All bytes are checked when a repository is opened. The bridge currently serialises full node projections. Treat it as a small-graph tool. These bounds do not apply to live graphs, which allow 4,096 operations. Model loading, QLM session decoding, numerical inference, mutable database history and full Cypher support are outside this preview.
