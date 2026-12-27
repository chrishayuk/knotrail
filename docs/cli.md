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
| `migrate DATABASE HEAD NEW_REPOSITORY` | Experimental. Carry every revision up to HEAD over to [ordered2 commits](ordered2.md#carry-a-history-over). The journal is only read |

Results are JSON on stdout. IDs and node values use decimal strings to preserve 64-bit precision in JavaScript. Errors use stderr and exit code 1. Of the commands above, only publish and migrate write to a SQLite file, and migrate only to a new one. A command that is given a file of another kind says what the file is and which commands read it. Use a private dedicated journal. Other output paths must be new. Discard incomplete files after failed writes. A computed root describes observed bytes. Verify independently pinned roots before relying on content and compare the returned root on each use.

The commands above share these bounds. The CLI caps snapshots at 64 MiB and queries at 100,000 visits. The HTML viewer accepts 1–512 nodes and at most 4,096 uses. It embeds all displayed data in one file, so keep that file as private as the input. There is no network service. The visual overview may group parallel connections. Inspect the slots for their separate identities.

## Look into an ordered2 repository

**Experimental,** like the [format](ordered2.md). These commands read a repository that the library wrote with `ordered2::Repository`, that `migrate` made, or that a live graph keeps in `graph.db`:

```text
knotrail migrate grid.db "$head" grid.commits
knotrail inspect grid.commits
knotrail log grid.commits main
knotrail show grid.commits main 4
knotrail diff grid.commits 3f9a main
knotrail audit grid.commits 1000
```

| Command | Result |
|---|---|
| `inspect REPOSITORY` | Every branch with its tip, the state of the graph there and its size |
| `log REPOSITORY COMMIT [MOST]` | The commit and those before it, with parents and sizes, each after all that continue it. It lists 100 unless told otherwise, and `revisions` counts all |
| `show REPOSITORY COMMIT ID` | One occurrence: its declaration, what it `reads` in slot order and what it is `read_by` |
| `diff REPOSITORY COMMIT COMMIT` | Occurrences and uses that the two declare differently, before and after |
| `reach REPOSITORY COMMIT ID` | All that an occurrence depends on and all that depends on it, the nearest first |
| `why REPOSITORY COMMIT ID INPUT` | The shortest way by which the first depends on the second |
| `audit REPOSITORY [COMMIT] STEPS` | Rebuild every graph and replay every change, up to a commit or for all branches. Refuses if there are more commits than STEPS |

**COMMIT** is the name of a branch, or a commit by at least its first four hexadecimal digits. Whatever could mean two commits is refused.

**Nothing is changed.** No command here creates or changes a file, not even the files that SQLite puts beside a database. Another process may have the repository open and publish meanwhile. If that spoils a read, the command reads again, and gives up if the file keeps changing.

**A repository left by a stopped process** can usually be read as it is. If its log has no index, or if there is a journal to undo, only a writer can put that in order. The command then says so at once. Open the repository with `Repository::open` in the library, which repairs it.

**Everything is read into memory and checked first,** packs included. A repository larger than memory needs the library, which can [map its packs](ordered2.md#repository-packs-and-recovery).

- IDs, origins, weights and numbers in properties are decimal strings. A property names its `type`: `bool`, `int`, `uint`, `float`, `text`, `bytes` or `resource`. Bytes and pins are hexadecimal.
- `reach` and `why` follow every use. The repository does not know which ones an application delays.
- An audit does not say who published a history. Give it a commit from a trusted place. A branch only says where the file ends.
- `verify`, `query`, `view`, `repoint`, `publish`, `restore` and `migrate` work on ordered1 only.

## Run a graph that waits and changes

**Experimental.** The directory format will change, so do not keep anything in it that must survive an upgrade.

The demo is a small shop. A payment needs an order total and two of three approvals. A buyer watches deliveries and connects a backup supplier when one falls short. Continue in the scratch directory from above:

```sh
"$tool" live demo shop
"$tool" live observe shop ada=1 delivery=10 backup=4
"$tool" live observe shop price=2.5
"$tool" live observe shop grace=1
"$tool" live withdraw shop 2 grace
"$tool" live observe shop edsger=1
"$tool" live observe shop delivery=3
"$tool" live observe shop
"$tool" live correct shop 4 delivery 12
```

| Step | Look at | Why |
|---|---|---|
| Ada approves | `payment` waits for `price`, `grace` and `edsger` | It lists where the waiting starts, not only its own inputs |
| The price arrives | `total` is 30 | It waited for nothing else |
| Grace approves | `approval` and `payment` complete | One arrival wakes the whole chain |
| Grace withdraws | `payment` waits again | Her approval stays on record. `reinstate` makes it count again |
| Edsger approves | `payment` is 30 again | Same amount, different reason |
| A delivery of 3 | `stock` is 3, `buyer` is 1 | The buyer reacts. Edits apply from the next tick |
| Nothing new | `stock` is 7 and reads `backup` too | The graph has a connection that nobody typed in |
| The report was wrong | `stock` is 12 and reads only `delivery` | The buyer never had a reason to act |

Every command is a new process. It takes a lock, resumes, makes one change, saves and prints the last tick. If it refuses, nothing changes. If another command holds the lock for more than five seconds, it gives up.

| Command | Result |
|---|---|
| `live demo DIR` | Create the shop in a new directory |
| `live start DIR PLAN.json` | Create your own graph |
| `live try DIR PLAN.json` | Run another plan on the same observations, report what would change and save nothing |
| `live revise DIR PLAN.json` | Follow another plan from the first tick on |
| `live check DIR` | Compare every result with a run from nothing. What differs is listed under `mismatches`. `compared` and `not_compared` count the results, and nothing is known about the latter. The exit code is 0 either way |
| `live observe DIR [NAME=VALUE ...]` | Run one tick. Inputs without a value keep their last one |
| `live status DIR [TICK]` | Show any tick on the graph it ran on |
| `live reach DIR NAME` | List all that an operation depends on and all that depends on it |
| `live why DIR NAME INPUT` | Show the shortest way by which an operation depends on another |
| `live correct DIR TICK NAME VALUE` | Replace a result at one tick. Use `original` as the value to undo it |
| `live withdraw DIR TICK NAME` | Let an observation stop counting |
| `live reinstate DIR TICK NAME` | Let it count again |

Put `--most N` first, as in `live --most 20 observe DIR price=3`, to refuse a change that would take more than N operations, everything it wakes included. `spent` in the output shows what a change took. `logical` counts the same whatever was cached, and `physical` counts what ran. See [budgets](compute.md#what-a-call-may-spend).

An input keeps the last value it was told. `correct` and `withdraw` at one tick therefore also reach later ticks, up to the next observation of that input.

### Ask what depends on what

`live why shop payment grace` says that `payment` reads `approval` in slot 1, and `approval` reads `grace` in slot 1. If there is no way, `is_dependent` is false and `path` is null.

`live reach shop grace` lists under `needed_by` what a change of `grace` can affect, the nearest first, and under `depends_on` what `grace` itself rests on.

Both look at the graph as it is now, with every connection that it has made so far. An operation that made a connection is not listed for that, because the graph holds the connection and not its reason. Neither command changes anything.

### Change the computation and not the answer

A bill needs a total. An audit records how that total came about. Run this from the repository root, where the two plans are:

```bash
knotrail live start sales cli/plans/audit.json
knotrail live observe sales left=3 right=4
knotrail live try sales cli/plans/audit-swapped.json
knotrail live revise sales cli/plans/audit-swapped.json
knotrail live revise sales cli/plans/audit.json
```

| Step | Look at | Why |
|---|---|---|
| Two numbers | `total` is 7, `bill` is 70 | `audit` is a fingerprint of everything behind the total |
| The swap is tried | `replaced` lists `total` without a difference, `noticed` lists only `audit` | Nothing is saved. The bill would stay 70 |
| The operands swap | `ran` lists the total and the audit. `bill` is under `kept_with_new_provenance` | The total is still 7, and the way to it is new |
| They swap back | `ran` is empty, and the audit and the root are the first ones again | Every result was seen before |

`revise` works everything out again from the same observations on another plan. A plan that lacks an observed input, or gives the ID of an input to something else, is refused, and nothing on disk changes. A correction made with `correct` stays with the ID of its operation as long as the new plan has that operation. A plan that lacks an operation that was corrected or withdrawn is refused as well, until that is taken back.

### Try a plan first

`try` runs a plan on every tick so far and compares each operation that both plans have, to the last bit.

| Field | Meaning |
|---|---|
| `is_noticed` | Whether anything that the new plan leaves alone gave another result. Null before the first tick, because there is nothing to compare |
| `noticed` | Those operations, with the first tick at which they differ. A value of null means that it waits |
| `replaced` | Operations that the plan declares differently or lacks, with their own first difference |
| `new` | Operations that only the new plan has |

If nothing is noticed, the new plan did as well as the old one **on this history**. An observation that nobody has made yet can still tell them apart. To keep the evidence with a change, use [substitution](substitution.md) in Rust.

### Write a plan

A plan lists operations with an ID, a unique name, what they do and what they read. The [shop](../cli/plans/shop.json) is one. A weight defaults to 1.

| `does` | Result |
|---|---|
| `"input"` | The last value observed. Waits until there is one |
| `"sum"`, `"product"` | Combines each value times its weight |
| `"fingerprint"` | A number that stands for the whole history of what it reads. It changes when that does, even if the values stay the same, and so at every tick on which an input remembers its last value |
| `{"at_least": {"needed": 2}}` | 1 once enough of what it reads is not zero, 0 once that is impossible. Waits in between |
| `"none"` | 1 as long as nothing it reads is known to be other than zero, else 0. What has no value yet does not count, so this rests on absence and never waits |
| `{"connect": {"below": 10, "from": 9, "to": 10}}` | The first time its weighted sum is below the bound, makes a sum or product read one more operation. Reports 0 before, 1 at that tick and 2 afterwards |

A plan holds up to 4,096 operations. One that could ever read itself in a circle is refused, connections included, and the refusal lists the IDs of one such circle in the order in which they read each other. Values must be finite.

These calculations belong to the CLI. To run your own code, implement [`Operations`](compute.md) in Rust. A command resumes the whole history first, so its cost grows with the number of ticks.

## Output and failures

Use `knotrail --help` for syntax and `knotrail --version` for the build version. The binary name is `knotrail` and the Cargo package name is `knotrail-cli`. See [installation](getting-started.md).

| Operation | JSON fields on success |
|---|---|
| Snapshot creation, inspection, verification, edit, publication, HTML export and restore | `root`, `parent`, `nodes`, `edges`, `profile` |
| Query | `root`, `query`, `visits`, `result` (IDs, node objects or a numeric count) |
| Audit of a journal | `root`, `revisions` |
| Inspect a repository | `profile`, `packs`, `branches` with `name`, `commit`, `state`, `nodes` and `edges` |
| Log | `commit`, `revisions`, `log` with `commit`, `parents`, `state`, `nodes` and `edges` |
| Show | `commit`, `id`, `label`, `origin`, `properties`, `reads`, `read_by` |
| Diff | `from`, `to`, and `nodes` and `edges` with `id`, `before` and `after`. Null means that it is not there |
| Reach | `commit`, `id`, `label`, `depends_on`, `needed_by` |
| Why | `commit`, `id`, `label`, `on`, `is_dependent`, `path` |
| Audit of a repository | `commit` or the number of `branches`, `revisions` |
| Migrate | `branch`, `revisions` with the `commit` for each `root`, `journal_bytes`, `commit_bytes` |
| Live status | `tick`, `ticks`, `root`, `operations` with `reads` and either `value` or `waits_for` |
| Live change | Also `changed_tick`, `ran` and `graphs_derived` |

Roots of ordered1 use all 64 hexadecimal digits. Use the literal `genesis` only as the first publication's expected parent. An audit limit counts revisions including the tip and genesis. Restore writes a new snapshot file and leaves the journal head unchanged.

- If a query reports `Limit`, count the starting lookup and all inspected slots. Retry with a larger bounded budget or narrow the pattern.
- On a stale parent, compare the expected tip with a trusted receipt before publishing again. An audit needs the actual expected tip.
- For an existing output path, choose a fresh filename. Keep the original and its receipt until the new snapshot verifies.
- An unsupported pattern must be rewritten within the [query subset](query-planning.md). The CLI accepts a single quoted pattern argument.
