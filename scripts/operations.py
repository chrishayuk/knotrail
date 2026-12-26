"""Render the operation cards. Run after grid-tour.py, pass --write to update."""
from pathlib import Path
import json, subprocess, sys, os
os.chdir(Path(__file__).resolve().parents[1])
dest = Path("docs/operations")
frames = json.loads((dest/"grid.json").read_text())["frames"]
def emit(name, text):
    path = dest/(name+".md")
    if "--write" in sys.argv:
        path.write_text(text)
    elif path.read_text() != text:
        sys.exit(f"Stale lesson {name}. Check the example and run scripts/operations.py --write")
intro = """# Fundamental operations

**Can a wire change without either power plant running again?** Start with [update](update.md), then [trace](trace.md) to check your prediction. Compare [a pending observation](observe.md) with [a reopened session](reopen.md). Both record zero calls, but only one already has an answer.

## Read the grid

North (1) → East (4) → Town (6). South (2) → West (5) → Town (6). Reserve (3) supplies East only when ordinary supply falls below 50. The application defines this rule. The engine follows the declared inputs.

Follow supply arrows downstream in the inspection snapshot. In the execution graph, a consumer holds its inputs in order, so Town reads East first and West second. Three extra delayed reads connect plants to their own previous tick.

In [Workbench](../../workbench/README.md), choose **Learn → Grid operations**. A blue outline selects a node. Green marks activation, amber marks execution, red flags low supply, grey marks unchanged or pending values and purple identifies a branch. Read the labels too. “Not examined” means this step left a node alone. “Same cause” means the engine checked its inputs and found no reason to run it again. “Remembered” retrieves an earlier result from memory. “Recalled” retrieves a saved result after reopening. A dashed line is on standby.

## Predict the next result

Run the [Rust example](../../examples/incremental.rs) with `cargo run --locked -p knotrail --example incremental --all-features`. The table counts operation calls across all ticks. Each row records a step in the example. The West edit starts a second session at the original inputs.

| Step | Tick | Town | Calls | Graph root prefix |
|---|---:|---:|---:|---|
"""
for f in frames:
    value = f['values'][-1]
    intro += f"| {f['label']} | {f['tick']} | {value if value is not None else 'pending'} | {len(f['ran'])} | `{f['root'][:9]}` |\n"
intro += """
Each pair in the Rust run list is [tick, node ID]. It records which calls ran, without claiming a parallel completion order.

A tick records inputs. A commit records a graph revision. The same graph root can yield different answers at different ticks. The short root shown here is for display only.

## Find an operation

This preview includes traversal, ordered1 snapshots, bounded queries and the journal. The six-node execution example uses experimental ordered2 and compute features. Operations that wait or edit the graph use the same features and a different story, a [small shop](../cli.md#run-a-graph-that-waits-and-changes) that you can run from the command line. Substitution lives on a separate research branch. A general visual editor for these experiments is planned. This guide and its recordings require the tutorial checkout.

"""
queries = {
 'single':('MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id',2,['4']),
 '*2..2':('MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id',3,['6']),
 'reverse':('MATCH (s {id:6})<-[:FEEDS]-(t) RETURN t.id',3,['4','5']),
 'filter':('MATCH (s {id:6})<-[:FEEDS]-(t) WHERE t.id = 4 RETURN t.id',3,['4']),
 'reserve':('MATCH (s {id:3})-[:FEEDS]->(t) RETURN t.id',2,[]),
 'count':('MATCH (s {id:6})<-[:FEEDS]-(t) RETURN count(t)',3,2)
}
cli = Path(os.environ.get("CARGO_TARGET_DIR","target"))/"debug/knotrail"
receipts=[]
for q,budget,result in queries.values():
    cmd = [cli,'query','workbench/Fixtures/supply.ktr',str(budget),q]
    got=json.loads(subprocess.check_output(cmd))
    assert (got['visits'],got['result'])==(budget,result)
    cmd[-2]=str(budget-1)
    short=subprocess.run(cmd,capture_output=True)
    assert short.returncode and not short.stdout
    receipts.append(got)
encoded=json.dumps(receipts,indent=2)+'\n'
if "--write" in sys.argv:
    (dest/'queries.json').write_text(encoded)
else:
    assert (dest/'queries.json').read_text()==encoded
steps = dict(node=1,edge=1,property=1,identity=2,update=2,remove=7,snapshot=1,commit=2,reopen=5,verify=5,branch=8,diff=2,merge=9,restore=10,evaluate=1,demand=4,schedule=1,cache=5,invalidate=3,recompute=2,observe=3,propose=4,apply=2,replay=6,trace=2,explain=4,profile=6,compare=10)
sub = dict(select='let region = BTreeSet::from([2]);',replace='&[node(2, "Twice")],',qualify='assert_eq!(bad.after.values, [0, 7, -4]);',rollback='assert!(rollback(&mut repo, "main", root, next.pin()).is_err());')
tours = {
 'shop':('demo shop','Waiting and changing','run-a-graph-that-waits-and-changes'),
 'audit':('start sales cli/plans/audit.json','Same answer, different reason','change-the-computation-and-not-the-answer'),
}
recorded = {name:json.loads((dest/(name+".json")).read_text())["frames"] for name in tours}
live = dict(learn=('shop','supply_chain',7),wait=('shop','approvals',1),wake=('shop','approvals',3),withdraw=('shop','approvals',4),audit=('audit','audit',2))
for line in Path('scripts/lessons.txt').read_text().splitlines():
    if line.startswith('# '):
        group=line[2:]
        intro+='\n### '+group+'\n\n'
        continue
    name,why,before,after,cost,key=line.split('|',5)
    title=name.capitalize()
    intro+=f'- [{title}]({name}.md) — {why}\n'
    demo='recipes' if name in ('insert','repoint') else 'incremental'
    status='Experimental · ordered2 and compute'
    more=''
    if name in sub:
        status='Experimental branch · engine/substitution at 99aeb5f'
        excerpt=sub[name]
        run='In a separate checkout of that commit, run `cargo run --example substitute --all-features`. This excerpt comes from `examples/substitute.rs`. The branch is outside the grid checks.'
        ui='Workbench has no substitution command. Compare the spreadsheet outputs by hand. For inputs 0, 7 and −4 the reference doubles each input. A pass-through formula agrees only at zero.'
    elif name in live:
        tour,demo,step=live[name]
        start,lesson,walkthrough=tours[tour]
        told=recorded[tour]
        excerpt=next(s.strip() for s in Path('examples/'+demo+'.rs').read_text().splitlines() if key in s)
        run=f'From the tutorial checkout run `cargo run --locked -p knotrail --example {demo} --all-features`. Find this excerpt in [the full Rust example](../../examples/{demo}.rs).'
        commands='\n'.join(f['command'].replace(' audit',' cli/plans/audit') for f in told[:step])
        more=f"""
## Try the CLI

```bash
knotrail live {start}
{commands}
```

The [walkthrough](../cli.md#{walkthrough}) says what to look for after each step.
"""
        ui=f'Choose **Learn → {lesson} → {told[step-1]["label"]}** (step {step}). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.'
    elif key in queries:
        status='Preview · bounded inspection'
        q,n,res=queries[key]
        excerpt=next(s.strip() for s in Path('cli/src/main.rs').read_text().splitlines() if 'cypher::parse(text)' in s)
        run='The [CLI](../../cli/src/main.rs) runs this Rust statement with a checked snapshot, query text and visit budget.'
        more=f"""
## Try the CLI

```bash
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr {n} '{q}'
```

Expect `{json.dumps(res)}` in {n} visits. Reduce the budget to {n-1} to see refusal without partial output.
"""
        ui='Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.'
    else:
        excerpt=next(s.strip() for s in Path('examples/'+demo+'.rs').read_text().splitlines() if key in s)
        run=f'From the tutorial checkout run `cargo run --locked -p knotrail --example {demo} --all-features`. Find this excerpt in [the full Rust example](../../examples/{demo}.rs).'
        if demo=='recipes':
            status='Preview · application-owned edit'
            ui='Use **Power grid → Repoint** on slot 1 of Generator 1. Choose 5 and compare the old revision. The build recipe also checks missing targets in Rust.'
        else:
            i=steps[name]
            f=frames[i-1]
            ui=f'Choose **Learn → Grid operations → {f["label"]}** (step {i}). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.'
        if name in ('repoint','restore','verify','snapshot','commit'):
            more='\nFor the ordered1 snapshot equivalent follow the [CLI journal walkthrough](../cli.md). It uses the twelve-node fixture and a separate storage profile.\n'
        if name=='propose':
            more+='\nTo propose a new connection instead of choosing a declared one, see [learn](learn.md). The grid tests selection only.\n'
    if name in ('traverse','expand','reverse'):
        ui='Choose **Learn → Grid operations → Query original grid…** and select **'+{'traverse':'Two hops','expand':'One hop','reverse':'Reverse'}[name]+'**. Run the query, then lower the visit limit and retry. '+ui
    emit(name,f"""# {title}

[Operations](README.md) · {group} · {status}

{why}

| Before | After |
|---|---|
| {before} | {after} |

## Follow the Rust call

{run}

```rust
{excerpt}
```
{more}
## In Workbench

{ui}

## Cost and limits

{cost}

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
""")
emit('README',intro+'\n[Try the spreadsheet, build and supply examples](../cookbook.md).\n')
print('Operation cards and six exact-budget / one-short query pairs passed.')
