//! Read a public graph by pin. Record an external assessment on a disposable copy only.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::{
    evidence::{independence, Definition},
    qualify,
    replay::reopen,
};
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(pin: Pin) -> String {
    pin.iter().map(|v| format!("{v:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    key: String,
    expected: i64,
    actual: Option<i64>,
    work: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    branch: String,
    objective: String,
    population: String,
    protocol: String,
    budget: String,
    cases: Vec<Case>,
}
fn inspect(g: &Graph<'_>, root: Id) -> R<J> {
    let subject = Definition::at(g, root)?;
    let mut seen = BTreeSet::new();
    let mut todo = vec![root];
    let mut links = vec![];
    let mut labels = BTreeMap::new();
    let mut props = BTreeSet::new();
    for node in g.nodes()? {
        *labels.entry(node.record.label).or_insert(0usize) += 1;
        for (key, _) in node.record.properties() {
            props.insert(key);
        }
    }
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        for edge in g.row(id)?.uses() {
            links.push(json!([
                id,
                edge.slot,
                edge.id,
                edge.record.label,
                edge.target,
                edge.port
            ]));
            todo.push(edge.target)
        }
    }
    let unknown = independence(&BTreeMap::new(), subject, &BTreeSet::new())?;
    Ok(
        json!({"pin":hex(g.commit()),"state":hex(g.state()),"root":root,"labels":labels,"properties":props,"reachable":seen,"uses":links,"independence_without_declaration":format!("{unknown:?}")}),
    )
}
fn save(f: &mut Repository, s: &mut Store<'_>, pin: &str, root: Id, r: Scope) -> R<String> {
    let g = reopen(s, pin)?;
    let parent = Definition::at(&g, root)?.revision;
    if f.head(&r.branch)? != Some(parent) {
        return Err("stale scope".into());
    }
    if r.cases.is_empty()
        || r.cases.len() > 1024
        || [&r.objective, &r.population, &r.protocol, &r.budget]
            .iter()
            .any(|k| k.trim().is_empty())
    {
        return Err("scope".into());
    }
    let mut keys = BTreeSet::new();
    let nodes = g.nodes()?;
    let id = nodes
        .iter()
        .map(|n| n.id)
        .max()
        .ok_or("empty")?
        .checked_add(1)
        .ok_or("id")?;
    let mut next = 0;
    for n in &nodes {
        for e in g.row(n.id)?.uses() {
            next = next.max(e.id)
        }
    }
    let mut edits = vec![Edit::PutNode(
        id,
        Body::new(
            "assessment",
            id,
            &[
                ("source", Value::Text(pin)),
                ("objective", Value::Text(&r.objective)),
                ("population", Value::Text(&r.population)),
                ("protocol", Value::Text(&r.protocol)),
                ("budget", Value::Text(&r.budget)),
            ],
        )?,
    )];
    let mut links = vec![];
    let mut link = |target, role: &str| -> R<()> {
        next = next.checked_add(1).ok_or("edge id")?;
        links.push(EdgeDecl {
            id: next,
            target,
            port: 0,
            weight: 1.,
            body: Body::new(role, next, &[])?,
        });
        Ok(())
    };
    link(root, "subject")?;
    for (slot, c) in r.cases.iter().enumerate() {
        if c.key.trim().is_empty() || !keys.insert(&c.key) {
            return Err("duplicate or blank case".into());
        }
        let n = id.checked_add(1 + slot as u64).ok_or("case id")?;
        let mut p = vec![
            ("key", Value::Text(&c.key)),
            ("expected", Value::Int(c.expected)),
            ("work", Value::Uint(c.work as u64)),
        ];
        if let Some(a) = c.actual {
            p.push(("actual", Value::Int(a)))
        }
        edits.push(Edit::PutNode(n, Body::new("case", n, &p)?));
        link(n, "assessed")?;
    }
    edits.push(Edit::SetRow(id, links));
    let c = commit(s, &[parent], &edits)?;
    let new = hex(c.clone().admit(s)?);
    f.publish(&r.branch, &c, &[])?;
    Ok(new)
}
fn checked(g: &Graph<'_>, store: &Store<'_>, root: Id) -> R<J> {
    let mut out = vec![];
    for n in g.nodes()? {
        if n.record.label != "assessment" {
            continue;
        }
        let text = |key: &str| -> R<String> {
            match n.record.get(key) {
                Some(Value::Text(v)) => Ok(v.into()),
                _ => Err("scope".into()),
            }
        };
        let pin = text("source")?;
        let src = reopen(store, &pin)?;
        if g.parents()? != [src.commit()] {
            return Err("require direct parent".into());
        }
        let row = g.row(n.id)?;
        let e = row.uses().first().ok_or("subject")?;
        if e.record.label != "subject" || e.target != root {
            continue;
        }
        Definition::at(&src, root)?;
        let mut baseline = vec![];
        let mut observed = vec![];
        let mut work = 0u64;
        for e in &row.uses()[1..] {
            let r = g.get(e.target)?.record;
            let (Some(Value::Text(k)), Some(Value::Int(expected)), Some(Value::Uint(w))) =
                (r.get("key"), r.get("expected"), r.get("work"))
            else {
                return Err("case".into());
            };
            if r.label != "case" || e.record.label != "assessed" {
                return Err("role".into());
            }
            let score = match r.get("actual") {
                Some(Value::Int(a)) => Some(i64::from(a == expected)),
                None => None,
                _ => return Err("outcome".into()),
            };
            baseline.push((k.to_string(), Some(1)));
            observed.push((k.to_string(), score));
            work = work.checked_add(w).ok_or("overflow")?;
        }
        out.push(json!({"source":pin,"objective":text("objective")?,"protocol":text("protocol")?,"budget":text("budget")?,"population":text("population")?,"matched":qualify(&baseline,&observed)?,"work":work}));
    }
    Ok(json!(out))
}
fn main() -> R<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if !(3..=4).contains(&args.len()) {
        return Err("graph pin root [record]".into());
    }
    let mut f = Repository::open(std::path::Path::new(&args[0]), Durability::Device)?;
    let mut s = f.load(Verify::Now)?;
    let root = args[2].parse()?;
    let mut pin = args[1].clone();
    if let Some(op) = args.get(3) {
        if op != "record" {
            return Err("action".into());
        }
        pin = save(
            &mut f,
            &mut s,
            &pin,
            root,
            serde_json::from_reader(std::io::stdin())?,
        )?;
    }
    let g = reopen(&s, &pin)?;
    let mut view = inspect(&g, root)?;
    view["assessments"] = checked(&g, &s, root)?;
    println!("{view}");
    Ok(())
}
