//! INVENT-010. Native graph edit study. Standalone research executable.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::{Path, PathBuf},
    time::Instant,
};
#[path = "dynamic/induce.rs"]
mod induce;
#[path = "dynamic/native.rs"]
mod native;
#[path = "dynamic/search.rs"]
mod search;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BRANCH: &str = "dynamic";
const EDITS: [[usize; 2]; 3] = [[0, 0], [1, 0], [1, 1]];
type Point = Vec<i64>;
type Move = (usize, [usize; 2]);
fn hex(p: Pin) -> String {
    p.iter().map(|v| format!("{v:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    salt: Id,
    domain: String,
    groups: Vec<Vec<[[usize; 2]; 2]>>,
    points: Vec<Point>,
    answers: Vec<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prior {
    path: PathBuf,
    pin: String,
}
#[derive(Deserialize, Serialize, PartialEq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
enum Policy {
    Teach,
    Fresh,
    Compact,
    Order,
    Execute,
    Atomic,
    Global,
    Repair,
    Random,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        cases: Vec<Case>,
        policy: Policy,
        prior: Option<Prior>,
        seed: u64,
    },
    Read {
        pin: String,
        points: Vec<Vec<Point>>,
    },
    Inspect {
        pin: String,
    },
}
#[derive(Default, Serialize)]
struct Cost {
    input_ops: usize,
    site_calls: usize,
    projection_calls: usize,
    tested: usize,
    compared_rows: usize,
    index_entries: usize,
    probes: usize,
    conflicts: usize,
    predicate_checks: usize,
    assignments: usize,
    cold_input_ops: usize,
    cold_site_calls: usize,
    raw_offers: usize,
}
fn fit(
    path: &Path,
    cases: Vec<Case>,
    policy: Policy,
    prior: Option<Prior>,
    seed: u64,
) -> Result<J> {
    if path.exists()
        || cases.is_empty()
        || cases.len() > 48
        || cases.iter().map(|e| e.salt).collect::<BTreeSet<_>>().len() != cases.len()
    {
        return Err("fresh path and 1..48 distinct salts".into());
    }
    let start = Instant::now();
    let mut store = Store::new();
    let mut edits = vec![];
    let mut root_ids = vec![];
    for (index, case) in cases.iter().enumerate() {
        root_ids.push(native::supply(case, index, &mut edits)?);
    }
    let before = commit(&store, &[], &edits)?;
    let parent = before.clone().admit(&mut store)?;
    let g = Graph::open(&store, parent)?;
    let prior_rules = if let Some(p) = prior.as_ref() {
        let db = Repository::open(&p.path, Durability::Device)?;
        let s = db.load(Verify::Now)?;
        let old = reopen(&s, &p.pin)?;
        induce::load(&old, policy == Policy::Order)?
    } else {
        vec![]
    };
    let init = start.elapsed().as_micros();
    let mut changes = vec![];
    let mut records = vec![];
    let mut work = Cost::default();
    for (i, (case, &[root, protected])) in cases.iter().zip(&root_ids).enumerate() {
        let view = native::compile(&g, root)?;
        let sibling = native::compile(&g, protected)?;
        if view.site_ids() != sibling.site_ids() {
            return Err("wrong protected binding".into());
        }
        let (solution, mut entry) = search::plan(
            &view,
            case,
            policy,
            &prior_rules,
            seed.wrapping_add(i as u64 * 139),
            &mut work,
        )?;
        if let Some(actions) = solution {
            entry["transaction"] = native::isolate(&g, &view, &actions, case.salt, &mut changes)?;
        }
        entry["root"] = json!(root);
        entry["protected"] = json!(protected);
        entry["nodes"] = json!(view.ops.len() + view.groups.len() + view.sites.len() + 2);
        entry["sites"] = json!(view.sites.len());
        records.push(entry);
    }
    let planner = start.elapsed().as_micros() - init;
    changes.push(Edit::PutNode(1, Body::new("reviewed", 1, &[])?));
    let changed = commit(&store, &[parent], &changes)?;
    let pin = changed.clone().admit(&mut store)?;
    let old = Graph::open(&store, parent)?;
    let new = Graph::open(&store, pin)?;
    for (i, case) in cases.iter().enumerate() {
        let [active, protected] = root_ids[i];
        let src = native::compile(&old, active)?;
        let dst = native::compile(&new, active)?;
        let guard = native::compile(&new, protected)?;
        let a = src.predict(&case.points, &mut work)?;
        let b = dst.predict(&case.points, &mut work)?;
        let c = guard.predict(&case.points, &mut work)?;
        let accepted = records[i]["accepted"] == true;
        if a != c
            || src.site_ids() != guard.site_ids()
            || if accepted { b != case.answers } else { b != a }
        {
            return Err("transaction broke authority".into());
        }
    }
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish(BRANCH, &before, &[])?;
    repo.publish(BRANCH, &changed, &[])?;
    let mut report = json!({"ok":true,"before":hex(parent),"pin":hex(pin),"prior":prior.map(|p|p.pin),"policy":policy,"records":records,"cost":work,"segments":[before.segment().bytes().len(),changed.segment().bytes().len()]});
    if policy == Policy::Teach {
        let (ops, receipt) = induce::detect(&old, &new, &root_ids)?;
        let c = commit(&store, &[pin], &ops)?;
        repo.publish(BRANCH, &c, &[])?;
        report["corrected"] = json!(hex(pin));
        report["pin"] = json!(hex(c.pin()));
        report["induction"] = receipt;
        report["segments"]
            .as_array_mut()
            .unwrap()
            .push(json!(c.segment().bytes().len()));
    }
    report["us"] = json!([init, planner, start.elapsed().as_micros() - init - planner]);
    Ok(report)
}
fn process(path: &Path, q: Request) -> Result<J> {
    match q {
        Request::Fit {
            cases,
            policy,
            prior,
            seed,
        } => fit(path, cases, policy, prior, seed),
        Request::Inspect { pin } => {
            let db = Repository::open(path, Durability::Device)?;
            let store = db.load(Verify::Now)?;
            let g = reopen(&store, &pin)?;
            Ok(json!({"ok":true,"rules":induce::load(&g,false)?}))
        }
        Request::Read { pin, points } => {
            let db = Repository::open(path, Durability::Device)?;
            let store = db.load(Verify::Now)?;
            let g = reopen(&store, &pin)?;
            let mut out = vec![J::Null; points.len()];
            let mut cost = Cost::default();
            for n in g.nodes()? {
                if n.record.label != "active" {
                    continue;
                }
                let i = native::uint(&g, n.id, "episode")? as usize;
                let rows = points.get(i).ok_or("missing panel")?;
                let a = native::compile(&g, n.id)?;
                let b = native::compile(&g, native::uint(&g, n.id, "sibling")?)?;
                out[i] = json!({"active":a.predict(rows,&mut cost)?,"protected":b.predict(rows,&mut cost)?,"sites":a.site_ids(),"sibling_sites":b.site_ids()});
            }
            if out.iter().any(J::is_null) {
                return Err("extra panel".into());
            }
            Ok(json!({"ok":true,"rows":out,"cost":cost,"content":hex(g.state())}))
        }
    }
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1).ok_or("dynamic PATH")?;
    for line in io::stdin().lock().lines() {
        let response = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|q| process(Path::new(&path), q));
        println!(
            "{}",
            response.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
