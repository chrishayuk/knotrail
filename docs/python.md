# Knotrail from Python

**Experimental, like the engine's `compute` feature under it.** `Graph` builds arithmetic with ordinary operators. The Rust engine runs it, keeps every result, and runs again only what a change affects.

[Build and run](#build-and-run) · [Edit](#edit-the-graph) · [History](#go-back-in-time) · [Probes](#ask-what-if) · [Save](#save-and-go-on-elsewhere) · [Replace a part](#replace-a-part-on-evidence) · [Numbers](#numbers) · [When something is refused](#when-something-is-refused) · [What it costs](#what-it-costs) · [What is missing](#what-is-missing)

Python 3.9 or later and nothing else is needed besides the native library. In a checkout, `bindings/check.sh` builds that, prints where it is and runs all tests. Then set `KNOTRAIL_LIBRARY` to it and `PYTHONPATH` to `bindings/python`.

Every Python block below is run by [a test](../bindings/python/tests/test_guide.py), one after the other, and prints what is shown under it. The Rust blocks are from [one program](../bindings/c/examples/guide.rs) that prints the same. It works on the engine itself, so it has to say what `Add` means and give every operation an ID. `Graph` does both for you. The program has the few helpers that the blocks call.

## Build and run

```python
from knotrail import Graph

graph = Graph()
x = graph.input("x")
y = 3 * x + 7

print(graph.run(y, x=10))
print(f"examined {graph.work.examined}, ran {graph.work.ran}")
```

```rust
let [x, three, times, seven, y] = [1, 2, 3, 4, 5];
let edits = [
    operation(x, "Input")?,
    number(three, 3.0)?,
    operation(times, "Multiply")?,
    number(seven, 7.0)?,
    operation(y, "Add")?,
    operands(times, [(1, three), (2, x)])?,
    operands(y, [(3, times), (4, seven)])?,
];
let mut store = Store::new();
let first = commit(&store, &[], &edits)?;
let tip = first.clone().admit(&mut store)?;
let graph = Graph::open(&store, tip)?;
let mut session = Session::new(Arithmetic, &graph, Options::DEFAULT)?;
let trace = session.observe(&graph, [(x, 10.0)])?;
println!("{:?}", session.value(0, y).ok_or("waits")?);
println!("{}", work(&session, &trace));
```

```text
37.0
examined 5, ran 5
```

`y` is an `Expression`: one operation of the graph, and no number. `3` and `7` are operations too, so there are five. Give another `x`, and three are examined: `x` itself, which is replaced, and the two that depend on it, which run.

```python
print(graph.run(y, x=20))
print(f"examined {graph.work.examined}, ran {graph.work.ran}")
```

```rust
let trace = session.intervene(&graph, 0, x, Some(20.0))?;
println!("{:?}", session.value(0, y).ok_or("waits")?);
println!("{}", work(&session, &trace));
```

```text
67.0
examined 3, ran 2
```

`graph.work` is what the last call did that changed or computed something. A read that finds its result leaves it as it is. A read that has to compute is a call of its own.

| | |
|---|---|
| `examined` | Operations that the engine looked at |
| `ran` | Those that it ran |
| `reused` | Those whose result was found instead |
| `events` | What happened to each, with its tick |
| `reads` | Uses that it looked at |
| `invalidated` | Results that the change put in doubt, each counted once |

An operation runs because it is in the graph, whether or not anything reads it. `run` returns one value and computes all, except [on demand](#compute-only-what-is-read).

## Edit the graph

An edit makes a new version of the graph. It is applied to all ticks by the next call that runs or reads something, or by `commit()`.

```python
graph.swap(y)
print(graph.run(y))
print(f"examined {graph.work.examined}, ran {graph.work.ran}")
```

```rust
let swapped = commit(&store, &[tip], &[operands(y, [(4, seven), (3, times)])?])?;
let swapped_tip = swapped.clone().admit(&mut store)?;
let trace = session.revise(&Graph::open(&store, swapped_tip)?)?;
println!("{:?}", session.value(0, y).ok_or("waits")?);
println!("{}", work(&session, &trace));
```

```text
67.0
examined 1, ran 1
```

The operands stay in their order, so `7 + 3 * x` is another graph than `3 * x + 7`, although the number is the same. Only the addition ran.

**Giving an input again is a change of its own**, also with the same number. `graph.run(y, x=20)` after the swap examines 4 operations and runs 1: the addition for the edit, and then three that are looked at for `x`.

```python
seven = y.operands[0]
graph.set_number(seven, 8)
print(graph.run(y))
print(f"examined {graph.work.examined}, ran {graph.work.ran}")
```

```rust
let eight = commit(&store, &[swapped_tip], &[number(seven, 8.0)?])?;
let tip = eight.clone().admit(&mut store)?;
let graph = Graph::open(&store, tip)?;
let trace = session.revise(&graph)?;
println!("{:?}", session.value(0, y).ok_or("waits")?);
println!("{}", work(&session, &trace));
```

```text
68.0
examined 2, ran 2
```

| Edit | |
|---|---|
| `graph.set_number(node, value)` | Another number in place of one in the graph, or another start of a parameter |
| `graph.set_operands(node, a, b)` | Read something else, in this order |
| `graph.swap(node)` | Exchange two operands |
| `graph.remove(node)` | Take out what nothing reads. Its number, `node.id`, is not used again until the graph is saved and opened. After that it can be |
| `node.named("error")` | Name an operation and get it back. The name is part of the graph, so the operation runs again |
| `graph.discard()` | Forget the edits since the last commit |

If the engine refuses an edited graph, for example because of a cycle, results stay those of the last commit and the edits wait to be mended or discarded.

A new expression is computed for every tick there has been, since an edit applies to all of them.

## Go back in time

`observe` starts the next tick. `run` works on the last one. Every tick can be read and changed later.

```python
graph.observe(x=1)
graph.observe(x=2)
graph.change(1, x=5)
print(graph.values(y))
graph.restore(1, x)
print(graph.value(y, 1))
```

```rust
session.observe(&graph, [(x, 1.0)])?;
session.observe(&graph, [(x, 2.0)])?;
session.intervene(&graph, 1, x, Some(5.0))?;
let values: Vec<_> = (0..session.ticks())
    .filter_map(|tick| session.value(tick, y))
    .collect();
println!("{values:?}");
session.intervene(&graph, 1, x, None)?;
println!("{:?}", session.value(1, y).ok_or("waits")?);
```

```text
[68.0, 23.0, 14.0]
11.0
```

`change` can replace any result, not only inputs, and `restore` takes that back. Several values given together are one change: all of them or none, and nothing is computed with only some of them. Names and expressions can both be keys: `graph.change(1, {x: 5, y: 0})`.

### Parameters

A parameter keeps its value from tick to tick until it is given another.

```python
learner = Graph()
question = learner.input("x")
a = learner.parameter("a", 2)
guess = (a * question).named("guess")
learner.observe(x=10)
learner.observe(x=10, a=3)
learner.observe(x=10)
print(learner.values(guess))
learner.change(1, a=4)
print(learner.values(guess))
```

```text
[20.0, 30.0, 30.0]
[20.0, 40.0, 40.0]
```

Underneath, **a parameter is an observation.** It is an operation that reads itself one tick earlier and gives that on, unless a value was observed or put there. So a new value is part of the history and not of the graph, and changing it at a past tick changes all later ticks up to the next one at which it was given. Its `start` is in the graph.

How a parameter is learned is yours to write. [`learning.py`](../bindings/python/examples/learning.py) has a rule of a few lines. [`histories.py`](../bindings/python/examples/histories.py) gives it one wrong answer, corrects that once 1,993 more have followed, and gets the same bits as a learner that never saw it.

### Compute only what is read

After each change the engine computes all that follows. If you change much and read little, let it wait:

```python
with graph.on_demand():
    graph.change(0, x=0)
    print(graph.work.ran)
    print(graph.value(y, 0), graph.work.ran)
    graph.change(0, x=20)
```

```text
0
8.0 2
```

At the end of the block the rest is computed. Applying a correction to 2,000 ticks one after another took 2.8 seconds like this. Without it, 1,000 ticks took 41, nearly all of it in the engine, which looks at every later tick again after each change.

## Ask what if

A probe tries values, tells you what would differ and takes everything back.

```python
found = graph.probe(y, x=100, tick=0)
print(found.value)
print(len(found.changes))
print(graph.value(y, 0))
```

```rust
session.probe(|probe| {
    probe.intervene(&graph, 0, x, Some(100.0))?;
    println!("{:?}", probe.value(0, y).unwrap_or(&f64::NAN));
    println!("{}", probe.effects().len());
    Ok::<_, Refusal<_>>(())
})?;
println!("{:?}", session.value(0, y).ok_or("waits")?);
```

```text
308.0
3
68.0
```

That asks an old version of a learner a new question: give `x` at an old tick, and the parameters are those of that tick. To ask the newest version, probe the next tick with what was learned from the last one:

```python
print(learner.probe(guess, x=7, tick=0).value)
print(learner.probe(guess, {question: 7, a: 5}, tick=learner.ticks).value)
print(learner.ticks)
```

```text
14.0
35.0
3
```

With the number of the next tick, a probe takes a value for a computed operation too, as it does at a tick that is there. `tick` is always the time: if an input has that name, give its value as `{expression: value}`.

`graph.fork()` gives a second graph with the same past, for a history that should stay. From then on neither sees what happens to the other. `fork[node]` finds an expression of the first graph in the fork, as long as neither has changed that operation. A `copy` or `pickle` of a graph is refused with `TypeError`, since both would work on one history.

```python
other = graph.fork()
other.change(0, x=0)
print(other.value(other[y], 0), graph.value(y, 0))
```

```text
8.0 68.0
```

## Save and go on elsewhere

A directory can hold several histories, each with its graph and all its ticks.

```python
graph.save("lines")
other.save("lines", "corrected")
```

```rust
let mut published = Repository::create(&directory.join("graph"), Durability::Device)?;
for commit in [&first, &swapped, &eight] {
    published.publish("main", commit, &[])?;
}
let sessions = Sessions::of(&mut published, Bits, CAPACITY)?;
sessions.save(&mut published, "main", &mut session)?;
```

Without a name, a history is called `main`. Any process can open one. Results are read from the file and not computed again.

```python
print(Graph.histories("lines"))
again = Graph.open("lines")
y = again.nodes[-1]
print(again["x"], again.ticks)
```

```text
['corrected', 'main']
x 3
```

```python
print(again.value(y, 2))
print(f"ran {again.work.ran}")
```

```rust
let mut repository = Repository::open(&directory.join("graph"), Durability::Device)?;
let mut store = repository.load(Verify::Now)?;
let sessions = Arc::new(Sessions::of(&mut repository, Bits, CAPACITY)?);
let session = sessions.open(&repository, "main", Arithmetic, &store, Options::DEFAULT)?;
let mut session = session.ok_or("no history of that name")?;
let graph = Graph::open(&store, session.revision())?;
let trace = session.demand(&graph, 2, [y])?;
println!("{:?}", session.value(2, y).ok_or("waits")?);
println!("ran {}", trace.ran());
```

```text
14.0
ran 0
```

Names are part of the graph, so `graph["x"]` finds an operation after opening. An expression without a name is found by its place in `graph.nodes`, so name what you want back.

**A graph has one history of its own:** the first that it is saved as, or the one that it was opened from. Saving there again goes on with it. Under any other name, or in another directory, `save` keeps a copy of how things are now, and the graph goes on with its own. To go on with the copy, open it.

**A save never replaces what somebody else has saved.** A name that is taken by another history is refused with `FileExistsError`. If somebody else has saved this graph's own history since, that is `HistoryChanged`. Save under another name, or open it again. The engine looks in the same transaction in which it writes the ticks, so no moment lies between.

**A graph that was opened stays in its directory.** It knows its edits only since then, and a history cannot begin in the middle. Saving it, or a fork of it, elsewhere raises `OpenedElsewhere` before anything is written. Save it under another name there, or copy the directory as a whole, while nobody writes to it, and save into the copy under a new name.

A path means what it means when you call. A later `os.chdir` changes nothing. The numbers of operations stay the same in a file.

**The edits are written before the ticks.** If the process stops between the two, the history opens with the new graph and the ticks of the last save, which are computed for it again. The same is left if somebody else saves new ticks, and no edit, in just that moment: their ticks stay, this graph's edits apply to them, and the save raises `HistoryChanged`. If several processes edit one history, let them take turns.

## Replace a part on evidence

Another formula can take the place of a part if whatever reads that part cannot tell. You choose the cases, the engine runs both graphs on them, and you look at the result before anything changes.

```python
x = again["x"]
times = y.operands[1]
attempt = again.try_instead(times, x * x + 2, cases=[{x: 1}, {x: 2}])
print(f"{attempt.verdict}, cases: {len(attempt.cases)}")
```

```rust
// x * x + 2 in place of 3 * x.
let [square, two] = [6, 7];
let edits = [
    operation(square, "Multiply")?,
    number(two, 2.0)?,
    operation(times, "Add")?,
    operands(square, [(5, x), (6, x)])?,
    operands(times, [(7, square), (8, two)])?,
];
let panel = Panel {
    operations: || Arithmetic,
    options: Options::DEFAULT,
    observations: vec![vec![(x, 1.0)], vec![(x, 2.0)]],
    scope: Scope::Graph,
    watched: [times].into(),
    needed: 2,
    from: 0,
};
let proposal = Proposal {
    original: session.revision(),
    region: &[times].into(),
    edits: &edits,
};
let tried = trial(&mut store, proposal, &panel)?;
let verdict = match tried.verdict() {
    Verdict::Accepted => "same",
    _ => "something else",
};
println!("{verdict}, cases: {}", panel.observations.len());
```

```text
same, cases: 2
```

**That is not a proof, and here it is wrong:** `x * x + 2` equals `3 * x` at 1 and 2 and nowhere else. An attempt says something about its cases and nothing about others. `apply` therefore looks at the past as well, since an edit applies to all ticks:

```python
import knotrail

try:
    attempt.apply()
except knotrail.CannotReplace as refused:
    print(f"tick {refused.tick}: {refused.before} would be {refused.after}")
```

```rust
let candidate = Graph::open(&store, tried.receipt.candidate)?;
session.probe(|probe| {
    probe.revise(&candidate)?;
    let found = probe
        .effects()
        .into_iter()
        .find(|effect| effect.node == times);
    if let Some(effect) = found {
        let (before, after) = (shown(&effect.before), shown(&effect.after));
        println!("tick {}: {before} would be {after}", effect.tick);
    }
    Ok::<_, Refusal<_>>(())
})?;
```

```text
tick 0: 60.0 would be 402.0
```

Had `x` never been 20, this would have been applied. Choose cases that could show a difference.

```python
attempt = again.try_instead(times, x + x + x, cases=[{x: 0.1}, {x: -7}, {x: 1e300}])
print(attempt)
attempt.apply()
print(times, again.values(y))
```

```text
same in 3 of 3 cases tried
x + x + x [68.0, 11.0, 14.0]
```

| | |
|---|---|
| `attempt.verdict` | `same`, `different` or `not enough`. Every result outside the part is compared, bit for bit, and the part's own |
| `attempt.cases` | What was given in each, both values, and the inputs that either waits for. `is_same` is None where both wait for the same: that is no difference, and no agreement either |
| `attempt.missing` | For `not enough`, what the engine says is lacking. No case is not enough, and neither is one that leaves an input out, unless `needed` asks for fewer. At least 1 is needed |
| `attempt.unused` | What nothing reads once it is applied. It stays and runs until you remove it |
| `attempt.apply()` | Computes every held tick in a probe, and then applies the replacement. Raises `CannotReplace` and changes nothing if the verdict is not `same`, if the graph has changed since, or if any tick would differ, and names the first |

- The cases are the ticks of an empty history, one after the other. A parameter begins with its start and not with what was learned, so give it in the first case.
- The replaced operation keeps its number and name. The replacement may read only what the part reads, or it is refused as `Misfit`. The part is the operation and what it needs, down to what the replacement reads.
- **Ticks that wait are compared by what they wait for.** If both formulas wait for the same inputs, that is no difference. If they wait for others, or one waits and the other has a value, it is one.
- **A value that you put in place with `change` can hide that the past differs.** The formula did not compute it, so nothing was compared there. If one stands in place of the replaced operation, `apply` refuses and names the ticks. The same holds inside the part, if only that value lets both formulas agree. Take it back with `restore`, here or in a `fork`, and try again. A changed input or parameter hides nothing, since both formulas compute from it.
- An expression that was written for the attempt leaves the graph again, whatever the verdict. Other edits that wait are committed first.
- A division by zero in any case ends the attempt with `OperationRefused`.
- The evidence is not kept on file, and tolerances are not offered. The engine has [both](substitution.md).

## Numbers

- **Every value is a 64-bit float.** An integer becomes the float that equals it, so `run` gives `37.0`. One that no float equals, such as 2**53 + 1, is refused with `ValueError` and not rounded. `bool`, text, `Decimal` and `Fraction` are refused with `TypeError`.
- **Operations are those of Python's `float`**: `+`, `-`, `*`, `/` and unary minus, one at a time and in the order of the graph. The same graph and inputs give the same bits, and the tests compare them with Rust. Nothing is simplified or regrouped.
- **Infinities and NaN** go through as IEEE 754 says, as inputs and results. All NaNs are kept as one. A number that is written into the graph has to be finite.
- **Division by zero** is refused, as Python does, and not infinite.
- **`-0.0` and `0.0`** are different values.
- **`sum([a, b])`** begins with 0, so it builds `0 + a + b`. That is one operation more, and it turns `-0.0` into `0.0`. `sum([b], a)` builds `a + b`.
- **Integers of NumPy** are integers here, as values, ticks and budgets. Of its floats only `float64` is a value, since that is a Python float.
- **`**` is left out**, since its last bit can depend on the platform.

## When something is refused

A refusal is an exception with a name, and the change it ends did not happen.

```python
import knotrail

graph = Graph()
x, z = graph.input("x"), graph.input("z")
ratio = x / z
graph.run(ratio, x=1, z=2)
try:
    graph.run(ratio, z=0)
except knotrail.OperationRefused as refused:
    print(refused.tick, type(refused.__cause__).__name__)
print(graph.value(ratio))
```

```text
0 ZeroDivisionError
0.5
```

A missing input is no refusal. What needs it waits, and reading that raises `Waiting`, unless you give a `default`. A default is for waiting only: everything else is still raised.

```python
tick = graph.observe(x=1)
try:
    graph.value(ratio, tick)
except knotrail.Waiting as waiting:
    print(waiting)
print(graph.value(ratio, tick, default=None))
graph.change(tick, z=4)
print(graph.value(ratio, tick))
```

```text
x / z at tick 1 waits for z
None
0.25
```

| What | Raises |
|---|---|
| An operand or key from another graph, or one that was removed | `ValueError` |
| A name that the graph does not have | `UnknownName`, with the names it has |
| A name that is taken | `ValueError` |
| A value for something that is computed, in `run` or `observe` | `ValueError`. `change` can do it |
| Something given twice | `ValueError` |
| Values that are no dict and no list of pairs, such as `run(y, 0)` | `TypeError` |
| A budget that is no integer, or below 0 | `TypeError` or `ValueError`, at once. The one before still holds |
| A tick that is not there | `Absent` |
| A cycle | `Cycle` |
| Removing something that has a value of its own at some tick | `Stranded` |
| More than a budget allows | `OutOfBudget` |
| `graph.stop()` from another thread | `Stopped` |
| `if x`, `x < 1` | `TypeError`, since an expression has no value of its own |

**`x == 1` is `False`** and builds nothing. Expressions can be keys, so two are equal only if they are the same operation. Compare what `run` or `value` gives.

### Interrupts and threads

**Ctrl-C can come after a change has taken effect.** The call then raises `KeyboardInterrupt` although the tick is there or the edits are committed. Nothing is half done, so look before you repeat a call: `graph.ticks` tells whether `observe` started a tick, and `graph.is_edited` whether edits still wait. `discard` takes back only those. An edit that is committed is undone by another edit. After an interrupted `save`, save again. If the interrupt comes just as an operation is called, Python can lose it, and the change is refused with `OperationRefused` instead.

**Calls from several threads take turns.** An edit made while another thread runs the graph waits until that has ended, and belongs to the next commit. Only `graph.stop()` does not wait. A stop that comes when nothing runs is lost, so send it again until the change has ended. What needs several calls, such as reading a value and then changing it, needs a lock of yours. `on_demand` is a way of working of the graph and holds for all threads.

**A graph and its forks share one store.** If two threads use them at the same time, a call can be refused as `Busy`. Nothing is lost then: call again, or keep a graph and its forks in one thread.

### Limits

```python
graph.budget(operations=2)
try:
    graph.run(ratio, x=8, z=2)
except knotrail.OutOfBudget:
    print("refused")
graph.budget()
print(graph.value(ratio))
```

```text
refused
0.25
```

`budget` bounds each change by operations examined, uses read and bytes of results. `Graph(limit=...)` bounds one pass whatever the budget says, at 1,048,576 operations. Nothing raises either by itself. `Graph(remembered=...)` is the bytes of old results held in case they are needed again.

## Underneath

`graph.store` and `graph.session` are the [engine as it is](bindings.md), with every cause and provenance. `graph.result(node, tick)` gives the engine's record. Read through them as you like. A change made through them is not seen by the `Graph`.

For operations of your own, such as calls to a model, use `Store` and `Session`. `Graph` has only arithmetic.

## What it costs

Every operation that runs calls back into Python. In a chain of 10,000 additions on an M3 Max with a load of 17 on 16 cores, one took 35 µs at best, which is 28,000 in a second, and 400,000 instructions. The same chain in Rust took about 16 µs and 71,000 instructions each, printing included. So arithmetic inside the native library could be about twice as fast here, or a few times at most. It is not built.

A graph of numbers is a way to learn and to test. The engine pays off when an operation takes much longer than this.

## What is missing

- Receipts, tolerances and later checks of [a replacement](substitution.md). The engine has them, and Python does not reach them yet.
- Merging two histories of a `Graph`. `Store.merge` merges their graphs.
- Withdrawing an observation, notes on commits, topics and graphs that edit themselves.
- Functions besides arithmetic, vectors, and types other than floats.
- Edits and ticks in one transaction, as said above.
- Much of the engine: evolutions, checkpoints, releasing old ticks, limits on what stays in memory, queries, differences between commits, and compaction, backup and recovery of a file. None of it is in `Store` and `Session` either. Use Rust or the command line for the file.
