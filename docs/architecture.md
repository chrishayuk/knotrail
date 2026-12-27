# Graph model and execution

**Embedded operation is a permanent requirement.** Applications must be able to open, validate, query, traverse and revise local graphs entirely in process and offline. Keep network, server, credential and deployment requirements out of the library. Any future service must be an optional consumer of the same public operations.

```mermaid
flowchart LR
    A[Application] -->|pin view| R[Resident rows]
    A -->|pin root| S[Immutable bytes]
    J[SQLite journal] -->|read one revision| S
    S --> V[Validate layout and inverse]
    R --> P[ScoredRow]
    V --> P
    P --> E[visit]
    E --> W[Ordered witnesses]
    W --> A
    V --> I[Bounded inspection]
```

## Three structural concepts

A **scoped occurrence** identifies one instance under a particular authority. A **typed value** has a domain and interpretation. A **directed use** connects a source slot to a destination and output port. A use has a role, an origin and a weight in the ordered1 profile. A snapshot node has a positive ID, a label, an integer value and an origin. The caller defines what the labels and origins mean.

In a graph publication identify a use by external scope, revision root, owner ID and original slot. Preserve that slot when a filter rejects earlier entries. A copied graph, a rebuilt index and a new body can have distinct validity scopes. An edit that moves slots requires an explicit correspondence before references can cross revisions.

## Embedding

For a sibling checkout add `knotrail = { path = "../knotrail" }` to a Rust application's dependencies. Enable the storage features only where needed. The [circuit](../examples/circuit.rs) supplies scored rows without allocating a graph object for each evaluation. The [grid](../examples/grid.rs) borrows rows from checked bytes with the same visitor.

The caller fixes a single view and passes three functions to [visit](../src/lib.rs). Fetch a total scored row, resolve a hop's destination and observe a contribution. A provider can hold references into immutable data. Any I/O that might fail must finish before returning a row. Visits hold at most an outer row and its current inner row. A provider cache has a separate lifetime and cost.

**Ordered expansion contract.** For each start, fetch its row once for that start. For each first hop, emit its direct contribution. If enabled, fetch the destination row and emit every second hop before advancing to the next first hop. Keep duplicates, self-uses and repeated starts. With first weight a, second weight b and factor f, calculate `(f * a) * b` in IEEE binary64. The observer sees the actual first hop and optional second hop. Observing a direct contribution precedes fetching its next row. Stop immediately on the first provider or observer error. The caller must discard staged results on error.

The application owns cancellation, start validation, score domain, overflow checks, admissibility, reduction, witness retention and budgets. Finite stored weights can still overflow a product. The inspection language uses edge uniqueness within a path. This policy must never leak into ordered expansion.

## Two ways to compute

| | Visitor | Incremental engine (experimental) |
|---|---|---|
| Entry point | `visit` | `compute::Session`, or `compute::Evolution` when operations edit the graph |
| Who drives | The application asks for each expansion | The engine finds and runs what a change affects |
| Storage | Any row provider | [ordered2](ordered2.md) commits |
| Keeps results | No | Yes, each named by its cause |
| Dependencies | One or two hops | The whole graph, with delays and choices made while running |

The visitor remains the supported interface. The [engine](compute.md) takes over the invalidation, history and session duties described below. The consumer still owns the operations and decides when equal values may be treated alike.

## Five orders

Code that treats these as one order can agree today and differ after the next edit.

| Order | Who decides it | How to get it back |
|---|---|---|
| Physical storage | Knotrail, and it may change at any time | Never needed. Compaction moves bytes and changes no answer |
| Outgoing slots | Whoever edits the row, for example through [`Outgoing`](../src/outgoing.rs) | Stored in every snapshot and commit |
| Arrival at a target | The application, through [`Incoming`](../src/incident.rs) | **Not stored by either format.** Save a key of its own with each use |
| Observation | The application, one tick at a time | Stored with the evidence. Values within one tick have no order |
| Execution | Knotrail, and it may change at any time | Never needed. A refused pass may have run operations whose results were dropped |

**Reduction order** belongs to the application. The engine hands over inputs in slot order and never adds them up. Floating-point addition is not associative, so the same terms in another grouping can differ in the last bits. If two runs must match exactly, keep the numerical method as well as the graph, and name it in `version`.

## Uses in order of arrival

Experimental, without a feature or dependency. `incident::Incoming` lists the uses of one target in the order in which they arrived, split by relationship. Neither format can answer that: ordered2 returns consumers by owner and edge ID.

- Changing the relationship keeps the place. Moving a use to another target appends it there.
- `visits` returns one entry for each arrival, with `None` for a filtered one, so an application can charge for what it looked at and stop at any point.
- `undo_append`, `restore` and the place returned by `revise` undo edits in reverse. A wrong place panics.
- `change` and `revise` act on the first use that matches. If two uses share a relationship and a source, a change of relationship cannot be undone exactly by changing it back. Keep the row, or remove and restore by place.
- Appending is cheap. Removing or restoring in the middle shifts every later place, so undoing many of them is quadratic. The caller must bound and charge that work.

The [arrivals example](../examples/arrivals.rs) queues lorries at a warehouse. Run it with `cargo run -p knotrail --example arrivals`.

## Outgoing uses by relationship

Experimental, without a feature or dependency. `outgoing::Outgoing` keeps the uses of one owner in slot order with an index by relationship. The application supplies the type of a use and says which relationship it has.

- `of` and `slots` read one relationship without looking at other uses. Equal uses stay separate.
- `visits` starts at any slot and returns one entry for each later slot, with `None` for a filtered one. A use is looked at only when its entry is taken.
- `remove` takes out one relationship and later slots close up. `restore` takes what `remove` reported and puts it back exactly.
- `pop` undoes `push`, and `replace` undoes itself, even among equal uses.
- `update` changes every use in place, for example to renumber targets. Slots stay as they are.
- An edit costs up to the length of the row. The index is in memory only and can be rebuilt by pushing the uses in slot order.

The two indexes are separate. An application that keeps both must edit both. The [round example](../examples/round.rs) plans a delivery van's stops. Run it with `cargo run -p knotrail --example round`.

## Owners of a value

Experimental, without a feature or dependency. `holders::Holders` finds every owner that holds a value under an attribute, in owner order. It copies no attributes: whoever stores them reports each change.

- `of` reads owners one at a time and touches no other value.
- `remove` undoes `insert` and the other way round, exactly. Nothing is left of a value that nobody holds.
- An owner that changes its value has to be removed from the old one separately.

## Both directions together

Experimental, without a feature or dependency. `linked::Linked` holds an `Outgoing` and an `Incoming` for every node and changes them together. Use it if you need both directions, so that no place that writes can forget one of them. It has nodes and uses only. [Attributes](#attributes-and-who-holds-a-value) and [ids](#ids-that-outlive-a-number) have structures of their own with the same node numbers. Names and limits stay with you.

- `link`, `replace` and `unlink` each return a `Change`. Handing the latest one to `undo` restores both orders exactly, so a `Reversal` for [`undo::attempt`](#edits-in-place-that-can-be-taken-back) is a few lines.
- A use that is replaced by one with the same target keeps its place among the arrivals there. With another target it arrives last.
- `close` ends a temporary region with the new numbers from [`compact::keep`](#keep-part-of-the-newest-nodes). It moves the nodes, rewrites the targets and rebuilds the arrivals. Uses by nodes of the region arrive again, by owner and then by slot, so the order does not depend on what was tried in between.
- It refuses to close if a node that stays needs a released one, or if an older node leads into the region. A refusal changes nothing.

**What closing costs.** It looks once at every use in the region and at all arrivals of each older node that the region uses. In a release build on a Mac, releasing all but one of 100,000 uses of one node took 2.5 ms, where taking each out of the `Incoming` by itself took 2.6 s. It is the other way round for a small region at a busy node: with 100,000 older arrivals and one use in the region it took 0.11 ms instead of 0.03 ms.

[The tests](../tests/linked.rs) compare random changes, their undoing and nested regions with two plain lists.

**On a real graph.** A trial copy of QLM keeps its edges in `Linked` instead of its own code. All of its 1,894 Rust tests pass, with 62 lines fewer. Closing a region of 4,096 nodes takes 0.59 ms instead of 6.1 ms, and building 20,000 nodes with 60,000 edges needs 12% less memory at the peak. Taking back many small refused edits takes about 7% longer. QLM has not adopted it.

## Attributes, and who holds a value

Experimental, without a feature or dependency. `attributes::Attributes` keeps at most one value for each attribute of a node, and finds the nodes that hold a value. It keeps [`Holders`](#owners-of-a-value) in step by itself.

- `set` and `clear` return a `Change`, and `undo` takes the latest one back exactly, the order of the attributes included.
- A value can refer to a node. You say which do with `Refers`. `reaches` reports them, so that [`compact::keep`](#keep-part-of-the-newest-nodes) keeps those nodes too, and `close` gives them the new numbers.
- `close` refuses if a value that stays refers to a released node, or an older node into the region.
- A node looks through its attributes one by one. That suits a few, not hundreds.

**Closing several structures together.** Each `close` can refuse. Ask `can_close` of all of them first, and then close them. Report the uses *and* the references when you call `keep`:

```rust
let new = keep(start..links.len(), &wanted, |node, reach| {
    links.reaches(node, reach);
    attributes.reaches(node, reach);
})?;
links.can_close(&new)?;
attributes.can_close(&new)?;
ids.can_close(&new)?;
links.close(&new)?;
attributes.close(&new)?;
ids.close(&new)?;
```

**On a real graph.** The [trial copy of QLM](#both-directions-together) with its attributes here as well passes its Rust tests and has 95 lines fewer in production code. Peak memory for 20,000 nodes with three attributes each falls from 25.8 to 20.1 MB, and for closing a region of 4,096 nodes from 6.5 to 5.0 MB. QLM has not adopted it.

## Ids that outlive a number

Experimental, without a feature or dependency. A node number says where a node is. It changes when a region is closed, and it is given again after a node was released or an edit taken back. **Whoever holds on to a number can then read another node without noticing.** `identity::Identities` gives each node a `Handle` that is never given again. `number` returns where the node is now, or None if it is gone.

- A handle takes eight bytes for each node. Handles ascend with the numbers, so `number` is a binary search and needs no table. It takes constant time while nothing before the node was released.
- Taking nodes back does not take back how many handles were given. Store `given` together with the handles.
- A handle says that it is the same node, not that its content is unchanged.
- **A handle belongs to one graph with one history.** Two copies that both go on give the same handles to different nodes. Between graphs or machines, keep a name for the graph and its branch beside the handle.

[The tests](../tests/attributes.rs) compare both with a plain list that is searched in full, through changes, undoing and nested regions, and check that no released handle is ever found again.

## Edits in place that can be taken back

Experimental, without a feature or dependency. `undo::attempt` makes edits to a structure where it lies and keeps them only if the whole attempt succeeds. If it returns an error or panics between edits, everything is as it was. It suits working graphs whose indexes must stay in step and that are too large to copy first. Stored graphs do not need it, because a [commit](ordered2.md) never changes an earlier one.

- You say how to take back each kind of edit in a type that implements `Reversal`. It is separate from the structure, so keep it private and nobody else can take edits back. The engine keeps those records in order and applies them, the latest first.
- A limit bounds what those records may hold. An edit without room for its record is refused before it runs.
- Reads during the attempt see the edits so far. Edits can only be made through `Edits::apply`.
- `Work` says how much was changed, restored and held, also after a refusal.
- An edit that fails or panics must have changed nothing itself, and undoing must not panic. That is up to the structure.
- An attempt that ignores a refused edit and still succeeds keeps the others.

[The tests](../tests/undo.rs) build a graph with both directions and an index by colour, and compare all of it after stopping at every edit and at every limit.

## Correct an earlier step

Experimental, without a feature or dependency. `replay::Replay` is for state that is built by steps which follow each other: events, commands, sentences. It notes what each step read and wrote. When an earlier step is corrected or withdrawn, it runs a later one again only if something that it read is different now.

- A step reads and writes values by key through a `View`. **A key without a value counts as read too**, and `under` asks which keys of a topic have one. So a step that found nothing runs again once there is something.
- Each step sees what the steps before it wrote, also when it runs again. If it writes what it wrote before, nothing further is reached.
- A correction, or several at once, is made completely or not at all, also after an error, a panic, a bound or a stop. `trial` shows what a correction would do and takes it back.
- Name new things after `View::position`. A step then makes the same names whenever it runs. With the next free number, one step more or less would rename everything after it.
- Two values that compare equal must be equal for every later step. Hidden state that a value leaves out makes later steps wrong.
- All values that were ever written are kept, about 750 bytes per step in the [example](../examples/correction.rs). `settle` gives up the way back to old steps and frees what only they could find. Call it as often as you like.
- Comparing and cloning keys must not panic. A panic in a step, a value or a topic leaves no trace.

In a history of a million payments, correcting the first one ran 12 of them again. [The tests](../tests/replay.rs) compare more than 10,000 random corrections with running every step in order: each state in between, everything read, and the state after a refusal or a panic.

Steps have an order and share one state. For values that depend on each other as a graph, use [`compute`](compute.md).

## One line in the order of its links

Experimental, without a feature or dependency. `chain::follow` puts nodes in the order that their links give, or refuses. It is for sequences whose storage order means nothing.

- It refuses a second link on either side, two starts, a loop and a line that leaves the given nodes and comes back.
- `Links::is_inside` says which nodes belong to the line, such as one sentence of a document, and has to agree with the nodes that are passed in. A link across that border starts or ends the line.
- It reads at most two links on each side of a node and holds nothing that grows with the line. Reads can refuse, for example when a budget runs out.
- An error can come after some visits, so keep their effects apart until it succeeds.

## Keep part of the newest nodes

Experimental, without a feature or dependency. `compact::keep` is for temporary work at the end of a graph that numbers nodes by position. Given the nodes to keep, it finds everything among the newest nodes that they reach, and closes the gaps without changing the order.

If only so many may stay, `compact::keep_at_most` stops as soon as there are more, before it builds the table of new numbers. A refusal then takes one bit for each node of the range.

It changes nothing itself. [`linked::Linked`](#both-directions-together) can apply the outcome to both directions of the uses. Otherwise the caller checks the outcome, moves its nodes and rewrites references with the `Renumbering`:

- `Outgoing::update` rewrites targets and keeps every slot.
- For `Incoming`, first take every link that comes from the range out of the older targets, kept or not, because its source gets a new number. `Incoming::remove_where` does that in one go. Once all kept nodes are in place, put their links back, owner by owner and slot by slot. An early node can refer to a later one.

Older nodes must not refer to a node that is released. If they can refer to the range at all, pass those nodes as ones to keep and rewrite the references.

## What a conclusion rests on

Experimental, without a feature or dependency. "Nothing refers to this node" holds until something does, and nothing the conclusion had read changes at that moment. `watch::Watches` lets a conclusion name the topics it rests on, whether or not there is anything under them yet.

- `changed` returns the conclusions that rest on a topic, and they stop holding. `changed_through` follows conclusions that rest on other conclusions.
- Only conclusions that rest on the change are looked at.
- `restore` undoes any of these calls exactly if the change is taken back, the latest first. That includes `set` for a conclusion that did not hold before.
- The application decides what a topic is and **has to report every change under it**. Too coarse a topic only costs work. A missing one leaves a wrong conclusion in place.

**Changes that are taken back.** Inside [`undo::attempt`](#edits-in-place-that-can-be-taken-back), keep the graph and its conclusions in one structure:

- Change the graph and report it in one edit, and keep what `changed` returned in the record that takes the edit back. Undoing passes it to `restore`, the latest first.
- **Reaching a conclusion is an edit too.** Keep what `set` returned. Otherwise a conclusion about a new node outlives it, and seems to be about the next node with that number.
- Room is asked for before the edit runs. `resting_on` tells how many conclusions a report will end. Nothing tells it for `changed_through`, so follow the topics yourself or charge a bound.

**Numbers that are given again.** Let every conclusion about a node rest on a topic for its number as well. When a [region is closed](#keep-part-of-the-newest-nodes), report the number of each node in the region, and each use that one of them has or that leads to one. This ends all conclusions about released and moved nodes, and those of older nodes that a released or moved one used. The other conclusions stay. Conclusions are not carried over to the new numbers: reach them again, because a kept node can have lost users.

**Conclusions that end together.** If any change that matters ends all of them, no edit needs a record of its own. Keep them behind an `Arc`. Drop it when `affects` says yes, and let the mark of the attempt hold a clone, which is put back afterwards. An application can also refuse to reach conclusions while a region is open. Then none is about a number that the region gives back, and closing has nothing to report. A use from the region to an older node is still reported when it arrives. [QLM does both](../roadmap.md#a-trial-of-w17-on-qlm).

**Conclusions that rest on others.** Reach the other one first. It has to hold for `changed_through` to pass through it. Before you `forget` one, end those that rest on it, or a later change does not find them.

[The tests](../tests/watch_undo.rs) do this with `Watches` and `Ruled` side by side, and with conclusions that rest on others in `Watches`. After every step they work out again, from the whole graph, each conclusion that still holds, and compare which nodes it was about. They stop with an error and with a panic after each step, and at every limit, and compare everything with the state before.

**Many conclusions of one kind.** `Watches` stores each conclusion with its topics, in both directions. With a node number as conclusion and eight topics, that is about 2,000 bytes for each. Often the topics follow from the conclusion: "nothing refers to node 7" rests on uses of node 7. Then `watch::Ruled` needs a `Rule` that names, for a topic, the conclusions that could rest on it. It stores the conclusions alone, in about the memory of a set of them (some 20 bytes for a node number). `affects` asks without changing anything. The rest works as above, `restore` included. The [latest example](../examples/latest.rs) remembers which documents nothing replaces. Run it with `cargo run -p knotrail --example latest`.

| | `Watches` | `Ruled` |
|---|---|---|
| What a conclusion rests on | Whatever it read, listed each time | Follows from the conclusion and its value |
| If a dependency is forgotten | The list was incomplete once | The rule is wrong for all |
| Memory | Grows with the topics | That of the conclusions |

This is for structures that an application keeps itself. A [`compute`](compute.md) session finds what a changed graph affects on its own, but only along declared uses.

## One row of values per owner

Experimental, without a feature or dependency. `rows::Rows` keeps rows of equal width in one array, in the order in which their owners first got one. It suits numeric features of nodes.

- An owner without a row differs from one whose row is all zeros.
- Replacing a row keeps its position. `pop` takes back a new row.
- `rename_from` renames or removes the owners of the last rows, for example after [`compact::keep`](#keep-part-of-the-newest-nodes), and reads no other row.

## Values in order of arrival

Experimental, without a feature or dependency. `postings::Postings` finds the owners of a value, like `holders::Holders`, and also keeps values in the order in which they arrived. Use it where that order can change an answer, such as the last bits of a sum of scores.

**Memory.** Up to two owners take no memory of their own, up to 64 are kept in a list and more in a tree. `holders::Holders` does the same. The table of values only points into a list, because a table is copied whenever it grows. Tests compare both indexes with a table of trees while they are built, at up to 52 sizes, most of them around those at which a table grows, with 1 to 70 owners for each value. There neither needs more at the peak. A value that passes 64 owners asks for memory up to five more times, and the list and its tree exist together for a moment. That can add about a kilobyte in a very small index.

Lists give room back as owners leave, a released value leaves its place to the next new one without a list of free places, and an index that has released everything keeps only its table. In 1,216 edits that fill, prune and refill QLM's indexes, neither the peak nor what is kept is ever above that of its own index. It asks for memory more often in 58 of them. In a measurement of v0.6.0, 61,947 values had about one owner each:

| | Index-ordered map of trees | `Postings` |
|---|---:|---:|
| Highest, MB | 12.2 | 5.6 |
| Kept, MB | 12.2 | 4.5 |
| Allocations | 61,979 | 2,045 |

With 49,912 values and 6 owners each on average it was 8.5 and 7.7 MB, with 53,028 and 50,956 allocations.

- `try_reserve(additional)` makes room for new values before a bulk insert, and fails before anything changed. Lists of owners still grow on their own.
- `bucket` returns a single reference with the place and the owners. Keep it next to your own input to sort hits by place without looking anything up again.
- `remove_and_release` removes an owner, and gives up the place if that was the last one, in one lookup. If the owner was not there nothing changes.
- With `remove`, a value keeps its place while nobody holds it. `release` gives the place up, and a value that comes back afterwards is last.
- `get` finds one value without looking at others. Sort several by `place` to visit them in order.
- `iter` sorts all values each time.

## Numbers for names

Experimental, without a feature or dependency. `names::Names` gives names small numbers in order of arrival, for relationships and attributes. Copies can go their own way, and new names can be taken back with `truncate`. The same number can then mean another name.

A `Stamp` notes what all numbers mean at one time. `is_known` tells in one step whether they still mean the same in some copy. A name that was taken back and came again counts as another one.

## Would a plan close a cycle?

Experimental, without a feature or dependency. `acyclic::closes_cycle` checks planned dependencies together with the existing ones, before anything is written. The application says who depends on a node, and which of those links the plan is about to replace.

- `resident` returns a compact key for an existing node and `None` for one that is only planned. The check remembers what it has read by these keys, so they must be distinct and stay the same. A plain index is enough where the full name of a node also covers planned ones.
- The dependents of an existing node are read once for the whole plan.
- `charge` is called before every step, with the number of links to be looked at and the number of node names held in memory. Links that turn out not to matter are charged as well. An error ends the check at that point.
- The same graph and plan always give the same charges in the same order.
- It answers yes or no. It does not name the cycle.

## What some nodes reach

Experimental, without a feature or dependency. `walk::walk` visits everything that some nodes reach, once each, without recursion. The graph stays yours: at each node you return its neighbours, or that the walk should not go beyond it, or that it is done.

- Three orders, because results are often written down as they are found: `Breadth` takes the oldest find first, `Newest` the latest, and `Depth` goes deep, last neighbour first. The last two differ when a node is found twice.
- `charge` is called before a node is compared with those seen, also for one seen before, and is told how much the walk holds. The first error ends it, and nothing is called after that.

[The tests](../tests/walk.rs) compare each order with a plain version, call by call, and stop at every call. For a check on planned edges use [`acyclic`](#would-a-plan-close-a-cycle), and to close a range of numbers [`compact`](#keep-part-of-the-newest-nodes).

## Indexes, evidence and reuse

Physical positions are rebuildable. Binary search maps ascending logical IDs to row positions. A reverse entry points back to a specific owner and slot, allowing independent edits to parallel uses. Lookup costs logarithmic comparisons plus visited entries. Reverse membership is verified for the full graph before admission.

For reusable results retain the selected view, policies, inputs, ordered dependencies, origins and valid operations. Invalidate on any relevant change, including a newly eligible rival. The library supplies references and ordering. An application that promises resumability must also keep pending work, historical bindings, remaining budgets and any observations needed for legal future continuations. A root alone cannot reconstruct this session.
