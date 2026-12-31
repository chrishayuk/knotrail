# Reproduce CONTROL

Use Rust 1.88, cached locked crates and Python 3.12 with assertions enabled. Run `./run.sh` here. It checks the local alpha source manifest, runs the alpha and control tests, fits two fresh graphs, verifies the full teaching replay, compares the two result files byte for byte, and independently checks decisions using only past purchased signs. Outputs in this directory are frozen. The script writes new replay output under a temporary path. The optional machine-dependent timing command is `python3 -B timing.py /absolute/path/to/learn-control`.

## Research interface

Build using `cargo +1.88.0 build --offline --release --locked`. To create an isolated teaching graph from the synthetic supplier, run this from the control directory.

```sh
worker="${CARGO_TARGET_DIR:-target}/release/learn-control"
db="$(mktemp -d)/control.db"
pin=$(python3 -B -c 'import campaign,json;print(json.dumps(dict(op="fit",data=campaign.data())))' | "$worker" "$db")
echo '{"op":"read"}' | "$worker" "$db" "$pin" verify
echo '{"op":"next","observations":[false,false]}' | "$worker" "$db" "$pin"
```

A fit needs a new database path. The bare command prints a pin. A reader expects that exact head and JSON lines. The optional verify argument repeats the fit solely from the native evidence parent. Without verify it reads the policy directly. Next consumes zero to three historical audit responses. It accepts no future truth, time of recovery or family identifier. After three results it returns null. The caller controls timing, the actual evidence and payment. This is an experimental reader, with no live authorisation endpoint.

Waiting and sources are retrospective scorers with complete simulation panels. They must remain separate from any interactive prediction path. Compare uses Learn's paired measurement, assigning each alternative to the original ordered case vector. Its caller must ensure alignment. Fork runs the same histories on the original, edited and restored native revisions. The special branch is created only for the frozen learned tree and is never used to select or train that tree.

## Native records

The first commit has ordered teaching sessions. Every recovery session points to 64 ordered weak/useful occurrences. For corroboration, each observation denotes correctness of the primary, left and right offers, actual copy relationships and disclosed shared origin flags. The occurrence identity is the ordered use. The input generator uses a bit mask to transport those seven fields. Graph records store the named fields, and a choice can see only disclosed flags and previously revealed credit. Complete source histories are for offline scoring and teaching.

The child commit contains three timing trees with native Weak and Useful edges, along with the selected and alternative credit policies. The interpreter reads a compact transient representation from those edges. The two extra Core branches change exactly one audit time and restore it. A restored state equals the original content while its commit and parentage differ. The original fit scores belong only to the initial teaching decision. No requalification is implied for the edited branch.

## Consumer projections

* Public Zero XIII at 1d1f669, search-study/xiii/results/c-2-out.gz, roots only. The projection uses the source ordering in learn13.py and results13.py. It retains a score-activation indicator and the move, exact value and guarantee for five fixed policies. Identity is the original file digest plus row ordinal.
* QLM EMBED-003B, scripts/qualify/embeddings/natural/replication. Numeric projections of outcomes.json and method totals from replication.json. Each event uses its graph and event identity. No book text, hidden prompts or reserved panels are included.
* The compressed fixtures under fixtures/ are sufficient to replay. Optional regeneration on another machine uses `python3 -B extract.py ZERO_CHECKOUT QLM_REPLICATION_DIRECTORY` in a disposable copy. This overwrites only the two projections there. The extraction recomputes the source digest and checks method indexing and event coverage. The local refresh script records the original source locations.

All timers, source flags, task vocabulary, utility units, the branch grammar and the Boolean child rule are supplied. The reported measurements are for bounded environments and exposed consumer diagnostics.
