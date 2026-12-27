//! The v0.3 acceptance test from the roadmap: branch a large graph, change
//! both sides, compare, merge, compact and reproduce every past state.
//!
//! cargo run --release --all-features --example branches -- 1000000
mod support;

use knotrail::{
    ordered2::*,
    snapshot::{self, Pin},
};
use std::{collections::BTreeMap, env, fs, path::Path, process, time::Instant};
use support::*;

const MAIN: &str = "main";
const EXPERIMENT: &str = "experiment";
const COMMITS: u64 = 5;
const EDITS: u64 = 100;
const LIMIT: usize = 1_000;
const FANOUT: u64 = 2;

fn edge(id: u64, target: u64, weight: f64) -> Result<EdgeDecl, snapshot::Error> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new("FEEDS", 1, &[])?,
    })
}
fn build(n: u64) -> Outcome<Commit> {
    let rows = (1..=n).map(|id| {
        let first = FANOUT * (id - 1);
        let uses = (first..first + FANOUT).map(|e| edge(e + 1, scatter(e, n), 0.5));
        let body = Body::new("Op", id, &[("name", Value::Text("base"))])?;
        Ok((id, body, uses.collect::<Result<_, _>>()?))
    });
    Ok(load(&Store::new(), [1; 32], rows)?)
}
/// What must survive: every commit published so far and the state it names.
type Past = BTreeMap<Pin, Pin>;

fn publish(
    repo: &mut Repository,
    store: &mut Store,
    past: &mut Past,
    branch: &str,
    next: Commit,
) -> Outcome<Pin> {
    let tip = repo.publish(branch, &next, &[])?;
    next.admit(store)?;
    past.insert(tip, Graph::open(store, tip)?.state());
    Ok(tip)
}
/// Main edits weights on odd occurrences. The experiment renames even ones.
fn edits(branch: &str, round: u64, n: u64) -> Outcome<Vec<Edit>> {
    (0..EDITS)
        .map(|i| {
            let id = (scatter(round * EDITS + i, n / 2) - 1) * 2 + 1;
            Ok(if branch == MAIN {
                let e = FANOUT * (id - 1);
                Edit::ReplaceEdge(edge(e + 1, scatter(e, n), round as f64 + 1.0)?)
            } else {
                let name = format!("round {round}");
                Edit::PutNode(
                    id + 1,
                    Body::new("Op", id + 1, &[("name", Value::Text(&name))])?,
                )
            })
        })
        .collect()
}
fn reproduce(store: &Store, past: &Past, tip: Pin) -> Outcome<()> {
    for (commit, state) in past {
        assert_eq!(Graph::open(store, *commit)?.state(), *state);
    }
    // Rebuilds every ancestor from its records and replays its edits.
    assert_eq!(verify_history(store, tip, LIMIT)?, past.len());
    Ok(())
}
fn demonstrate(dir: &Path, n: u64) -> Outcome<()> {
    let mut repo = Repository::create(&dir.join("graph"), Durability::Device)?;
    let start = Instant::now();
    let first = build(n)?;
    let base = repo.publish_packed(MAIN, &first, &[])?;
    drop(first);
    repo.branch(EXPERIMENT, MAIN)?;
    let mut store = repo.load(Verify::Now)?;
    let mut past = Past::from([(base, Graph::open(&store, base)?.state())]);
    report("create_and_branch", start, 1);

    let mut tips = BTreeMap::from([(MAIN, base), (EXPERIMENT, base)]);
    let start = Instant::now();
    for round in 0..COMMITS {
        for (branch, tip) in &mut tips {
            let next = commit(&store, &[*tip], &edits(branch, round, n)?)?;
            *tip = publish(&mut repo, &mut store, &mut past, branch, next)?;
        }
    }
    report(&format!("commit_{EDITS}_edits"), start, 2 * COMMITS);
    let (ours, theirs) = (tips[MAIN], tips[EXPERIMENT]);

    let start = Instant::now();
    let changes = diff(&Graph::open(&store, ours)?, &Graph::open(&store, theirs)?)?;
    report("diff_branches", start, 1);
    let (nodes, edges) = (changes.nodes.len(), changes.edges.len());
    println!("changed nodes={nodes} edges={edges}");
    assert!(nodes > 0 && edges > 0);

    // An overlapping change to one row must be refused.
    let rival = commit(
        &store,
        &[base],
        &[Edit::RemoveEdge(FANOUT * (scatter(0, n / 2) - 1) * 2 + 1)],
    )?;
    let rival = rival.admit(&mut store)?;
    assert!(matches!(merge(&store, ours, rival, LIMIT)?, Merged::Conflicts(c) if c.len() == 1));

    let start = Instant::now();
    let Merged::Clean(merged) = merge(&store, ours, theirs, LIMIT)? else {
        return Err("compatible changes conflicted".into());
    };
    report("merge", start, 1);
    let tip = publish(&mut repo, &mut store, &mut past, MAIN, merged)?;
    let g = Graph::open(&store, tip)?;
    assert_eq!(g.parents()?, [ours, theirs]);
    let from_theirs = diff(&Graph::open(&store, ours)?, &g)?;
    let from_ours = diff(&Graph::open(&store, theirs)?, &g)?;
    assert!(from_theirs.edges.is_empty() && from_ours.nodes.is_empty());
    assert_eq!(from_theirs.nodes.len(), nodes);
    assert_eq!(from_ours.edges.len(), edges);

    let start = Instant::now();
    reproduce(&store, &past, tip)?;
    report(&format!("reproduce_{}_states", past.len()), start, 1);

    let start = Instant::now();
    repo.compact(&store, LIMIT)?;
    report("compact", start, 1);
    let start = Instant::now();
    let copy = repo.backup(&dir.join("backup"))?;
    report("backup", start, 1);
    drop((store, repo));
    let restored = copy.load(Verify::Now)?;
    assert_eq!(copy.head(MAIN)?, Some(tip));
    reproduce(&restored, &past, tip)?;
    println!(
        "nodes={n} commits={} all states reproduced after compaction and restore",
        past.len()
    );
    Ok(())
}
fn run() -> Outcome<()> {
    let n = env::args().nth(1).map_or(Ok(10_000), |x| x.parse())?;
    let dir = env::temp_dir().join(format!("knotrail-branches-{}", process::id()));
    fs::create_dir(&dir)?;
    let outcome = demonstrate(&dir, n);
    fs::remove_dir_all(dir)?;
    outcome
}
fn main() {
    finish(run());
}
