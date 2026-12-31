//! LEARN-UNIFY-007/1. Pinned scalar invocations feed discrete authority.
//! Only for trusted disposable INVENT-001 copies. No caller-supplied attributes.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[allow(dead_code)]
#[path = "authority.rs"]
mod authority;
#[allow(dead_code)]
#[path = "invent/language.rs"]
mod language;
#[allow(dead_code)]
#[path = "reference/online.rs"]
pub mod online;
const FIT: Id = 10_000_000;
const QUERY: Id = FIT + 1;
fn hex(p: Pin) -> String {
    p.iter().map(|v| format!("{v:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    id: Id,
    definition: Id,
    inputs: [i64; 2],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    group: String,
    event: String,
    arm: String,
    refs: Vec<Id>,
    base: f64,
    permission: String,
    pin: String,
    offer: String,
    gain: Option<f64>,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        pin: String,
        mode: String,
        calls: Vec<Call>,
        rows: Vec<Row>,
    },
    Predict {
        pin: String,
        calls: Vec<Call>,
        rows: Vec<Row>,
    },
    Read {
        pin: String,
        cut: Option<Id>,
    },
    Edit {
        pin: String,
        row: usize,
        port: usize,
        result: J,
    },
}
fn field(r: Record<'_>, key: &str) -> Result<Id> {
    match r.get(key) {
        Some(Value::Uint(n)) => Ok(n),
        _ => Err("missing id".into()),
    }
}
fn text<'a>(r: Record<'a>, key: &str) -> Result<&'a str> {
    match r.get(key) {
        Some(Value::Text(n)) => Ok(n),
        _ => Err("missing text".into()),
    }
}
fn link(from: Id, slot: usize, target: Id, role: &str) -> Result<EdgeDecl> {
    let id = from
        .checked_mul(16)
        .and_then(|n| n.checked_add(slot as Id))
        .ok_or("edge overflow")?;
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(role, id, &[])?,
    })
}
fn declare(
    g: &Graph,
    config: Id,
    source: &str,
    mode: &str,
    calls: Vec<Call>,
    rows: Vec<Row>,
) -> Result<Vec<Edit>> {
    if calls.is_empty() || calls.len() > 16384 || rows.is_empty() || rows.len() > 16384 {
        return Err("batch size".into());
    }
    let start = match g.occurrence(QUERY)? {
        Some(x) => field(x.record, "end")?,
        None => {
            if config == FIT {
                FIT + 2
            } else {
                field(g.get(FIT)?.record, "end")?
            }
        }
    };
    declare_at(g, config, source, mode, calls, rows, start)
}
fn declare_at(
    g: &Graph,
    config: Id,
    source: &str,
    mode: &str,
    calls: Vec<Call>,
    rows: Vec<Row>,
    start: Id,
) -> Result<Vec<Edit>> {
    let base = start
        .checked_add(3 * calls.len() as u64)
        .ok_or("overflow")?;
    let end = base.checked_add(rows.len() as u64).ok_or("overflow")?;
    let mut edits = vec![Edit::PutNode(
        config,
        Body::new(
            "context",
            config,
            &[
                ("source", Value::Text(source)),
                ("mode", Value::Text(mode)),
                ("start", Value::Uint(start)),
                ("base", Value::Uint(base)),
                ("end", Value::Uint(end)),
            ],
        )?,
    )];
    let mut targets = BTreeMap::new();
    for (i, c) in calls.into_iter().enumerate() {
        let n = start + 3 * i as Id;
        if targets.insert(c.id, n).is_some() || g.get(c.definition)?.record.label != "definition" {
            return Err("duplicate result or unknown producer".into());
        }
        edits.push(Edit::PutNode(
            n,
            Body::new("result", n, &[("id", Value::Uint(c.id))])?,
        ));
        let mut edges = vec![link(n, 0, c.definition, "producer")?];
        for (j, v) in c.inputs.into_iter().enumerate() {
            let a = n + 1 + j as Id;
            edits.push(Edit::PutNode(
                a,
                Body::new("literal", a, &[("value", Value::Int(v))])?,
            ));
            edges.push(link(n, j + 1, a, "input")?);
        }
        edits.push(Edit::SetRow(n, edges));
    }
    for (i, r) in rows.into_iter().enumerate() {
        if r.refs.is_empty() || r.refs.len() > 12 || (config == FIT) != r.gain.is_some() {
            return Err("invalid input arity or gain".into());
        }
        let id = base + i as Id;
        let mut data = vec![
            ("group", Value::Text(&r.group)),
            ("event", Value::Text(&r.event)),
            ("arm", Value::Text(&r.arm)),
            ("scope", Value::Text(&r.pin)),
            ("offer", Value::Text(&r.offer)),
            ("permission", Value::Text(&r.permission)),
            ("base", Value::Float(r.base)),
        ];
        if let Some(y) = r.gain {
            data.push(("gain", Value::Float(y)));
        }
        edits.push(Edit::PutNode(id, Body::new("offer", id, &data)?));
        let mut edges = vec![];
        for (port, key) in r.refs.iter().enumerate() {
            edges.push(link(
                id,
                port,
                *targets.get(key).ok_or("missing result")?,
                "use_result",
            )?);
        }
        edits.push(Edit::SetRow(id, edges));
    }
    Ok(edits)
}
fn edit(g: &Graph, row: usize, port: usize, key: J) -> Result<Vec<Edit>> {
    let config = g.get(QUERY)?.record;
    let base = field(config, "base")?;
    let id = base.checked_add(row as Id).ok_or("overflow")?;
    if id >= field(config, "end")? {
        return Err("row".into());
    }
    let uses = g.row(id)?;
    let old = uses.uses().get(port).ok_or("port")?;
    let (role, target) = if key.is_null() {
        ("withdrawn", old.target)
    } else {
        let k = key.as_u64().ok_or("invalid result")?;
        let mut found = None;
        for n in (field(config, "start")?..base).step_by(3) {
            if field(g.get(n)?.record, "id")? == k {
                found = Some(n);
                break;
            }
        }
        ("use_result", found.ok_or("result outside query")?)
    };
    if role == old.record.label && target == old.target {
        return Err("unchanged".into());
    }
    Ok(vec![Edit::ReplaceEdge(link(id, port, target, role)?)])
}
struct Batch {
    rows: Vec<authority::Row>,
    missing: BTreeSet<String>,
    trace: J,
}
fn read_rows(
    g: &Graph,
    config: Id,
    lib: &[language::Entry],
    cut: Option<&[language::Term]>,
) -> Result<Batch> {
    let meta = g.get(config)?.record;
    let base = field(meta, "base")?;
    let mut calls = vec![];
    let mut uses = vec![];
    let mut values = BTreeMap::new();
    let mut total = 0u64;
    for n in (field(meta, "start")?..base).step_by(3) {
        let row = g.row(n)?;
        let [producer, a, b] = row.uses() else {
            return Err("call shape".into());
        };
        let idx = producer.target.checked_sub(1).ok_or("definition")? as usize;
        let term = &lib.get(idx).ok_or("no definition")?.term;
        let value = |id| -> Result<i64> {
            match g.get(id)?.record.get("value") {
                Some(Value::Int(x)) => Ok(x),
                _ => Err("literal".into()),
            }
        };
        let x = value(a.target)?;
        let y = value(b.target)?;
        let (answer, cost) = language::execute(cut.map_or(term, |v| &v[idx]), x, y);
        total += u64::from(cost);
        let key = field(g.get(n)?.record, "id")?;
        values.insert(n, (key, answer));
        calls.push(json!({"id":key,"result_node":n,"definition":producer.target,"producer_use":producer.id,"inputs":[x,y],"input_nodes":[a.target,b.target],"input_uses":[a.id,b.id],"value":answer,"visits":cost,"status":if answer.is_some(){"value"}else{"refused"}}));
    }
    let mut rows = vec![];
    let mut missing = BTreeSet::new();
    for id in base..field(meta, "end")? {
        let r = g.get(id)?.record;
        let event = text(r, "event")?.to_string();
        let mut attrs = vec![];
        for (port, e) in g.row(id)?.uses().iter().enumerate() {
            let (key, v) = values.get(&e.target).ok_or("dangling use")?;
            let live = match e.record.label {
                "use_result" => true,
                "withdrawn" => false,
                _ => return Err("unknown role".into()),
            };
            if !live || v.is_none() {
                missing.insert(event.clone());
            }
            // Missing events are excluded before scoring. A missing value is never an attribute.
            if let Some(x) = v {
                attrs.push(*x);
            }
            uses.push(json!({"row":id-base,"offer":text(r,"offer")?,"port":port,"edge":e.id,"result_node":e.target,"result":key,"status":if !live{"withdrawn"}else if v.is_none(){"refused"}else{"resolved"}}));
        }
        let Some(Value::Float(b)) = r.get("base") else {
            return Err("base".into());
        };
        rows.push(authority::Row {
            group: text(r, "group")?.into(),
            event,
            arm: text(r, "arm")?.into(),
            attrs,
            base: b,
            permission: text(r, "permission")?.into(),
            pin: text(r, "scope")?.into(),
            offer: text(r, "offer")?.into(),
            gain: match r.get("gain") {
                Some(Value::Float(y)) => Some(y),
                _ => None,
            },
        });
    }
    Ok(Batch {
        rows,
        missing,
        trace: json!({"calls":calls,"uses":uses,"visits":total}),
    })
}
fn audit(store: &Store, p: Pin, cut: Option<Id>) -> Result<J> {
    let g = Graph::open(store, p)?;
    let meta = g.get(FIT)?.record;
    let source = text(meta, "source")?;
    let model = reopen(store, source)?;
    let lib = language::library(&model)?;
    let fit = read_rows(&g, FIT, &lib, None)?;
    if !fit.missing.is_empty() {
        return Err("refused training result".into());
    }
    let (sel, mut out) = authority::fit(&fit.rows, text(meta, "mode")?)?;
    out["pin"] = json!(hex(p));
    out["content"] = json!(hex(g.state()));
    out["producer_pin"] = json!(source);
    out["fit"] = fit.trace;
    if g.occurrence(QUERY)?.is_some() {
        let masked = cut
            .map(|id| language::interrupt(&model, id, lib.len()))
            .transpose()?;
        let q = read_rows(&g, QUERY, &lib, masked.as_deref())?;
        let mut order = vec![];
        let width = fit.rows[0].attrs.len();
        // Validate metadata and arity even for unavailable events.
        let mut qs = q.rows;
        let config = g.get(QUERY)?.record;
        let base = field(config, "base")?;
        for (i, r) in qs.iter_mut().enumerate() {
            if g.row(base + i as Id)?.uses().len() != width {
                return Err("attribute arity".into());
            }
            if order.last() != Some(&r.event) {
                order.push(r.event.clone());
            }
            if q.missing.contains(&r.event) {
                r.attrs.clear();
            }
        }
        let stub: Vec<_> = qs
            .iter()
            .map(|r| authority::Row {
                group: r.group.clone(),
                event: r.event.clone(),
                arm: r.arm.clone(),
                attrs: vec![],
                base: r.base,
                permission: r.permission.clone(),
                pin: r.pin.clone(),
                offer: r.offer.clone(),
                gain: None,
            })
            .collect();
        authority::validate(&stub, false)?;
        qs.retain(|r| !q.missing.contains(&r.event));
        let mut results = BTreeMap::new();
        if !qs.is_empty() {
            let events = authority::events(&fit.rows, &sel, width, &qs)?;
            for row in events.as_array().ok_or("events")? {
                results.insert(row["event"].as_str().ok_or("id")?.to_owned(), row.clone());
            }
        }
        let events: Vec<_> = order
            .into_iter()
            .map(|key| {
                results.remove(&key).unwrap_or_else(
                    || json!({"event":key,"choice":null,"reason":"unavailable","votes":[]}),
                )
            })
            .collect();
        out["events"] = json!(events);
        out["query"] = q.trace;
        out["cut"] = json!(cut);
    } else if cut.is_some() {
        return Err("cut needs prediction".into());
    }
    Ok(out)
}
fn process(path: &Path, r: Request) -> Result<J> {
    let mut repo = Repository::open(path, Durability::Device)?;
    let mut s = repo.load(Verify::Now)?;
    let pin = match &r {
        Request::Fit { pin, .. }
        | Request::Predict { pin, .. }
        | Request::Edit { pin, .. }
        | Request::Read { pin, .. } => pin,
    };
    let g = reopen(&s, pin)?;
    let p = g.commit();
    let first = matches!(r, Request::Fit { .. });
    if let Request::Read { cut, .. } = r {
        return audit(&s, p, cut);
    }
    let head = repo.head("reference")?;
    if first {
        if head.is_some_and(|v| v != p)
            || g.occurrence(FIT)?.is_some()
            || g.get(1)?.record.label != "definition"
        {
            return Err("need original INVENT pin".into());
        }
        if g.nodes()?.iter().any(|n| n.id >= FIT) {
            return Err("source id range".into());
        }
    } else if head != Some(p) {
        return Err("stale reference revision".into());
    }
    let edits = match r {
        Request::Fit {
            mode, calls, rows, ..
        } => declare(&g, FIT, &hex(p), &mode, calls, rows)?,
        Request::Predict { calls, rows, .. } => declare(
            &g,
            QUERY,
            text(g.get(FIT)?.record, "source")?,
            "predict",
            calls,
            rows,
        )?,
        Request::Edit {
            row, port, result, ..
        } => edit(&g, row, port, result)?,
        _ => unreachable!(),
    };
    let c = commit(&s, &[p], &edits)?;
    let next = c.clone().admit(&mut s)?;
    let report = audit(&s, next, None)?;
    if first && head.is_none() {
        repo.branch_at("reference", p, &s)?;
    }
    repo.publish("reference", &c, &[])?;
    Ok(report)
}
fn main() -> Result<()> {
    let path = std::env::args().nth(1).ok_or("reference PATH")?;
    for l in io::stdin().lock().lines() {
        let reply = serde_json::from_str(&l?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            reply.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
