//! Isolated contextual authority study. Only declared direct groups are visible.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::Path,
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
    pub(crate) group: String,
    pub(crate) event: String,
    pub(crate) arm: String,
    pub(crate) attrs: Vec<i64>,
    pub(crate) base: f64,
    pub(crate) permission: String,
    pub(crate) pin: String,
    pub(crate) offer: String,
    pub(crate) gain: Option<f64>,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit { mode: String, rows: Vec<Row> },
    Read { pin: String },
    Predict { pin: String, rows: Vec<Row> },
}
pub(crate) fn validate(rows: &[Row], train: bool) -> R<()> {
    let first = rows.first().ok_or("empty rows")?;
    let mut seen = BTreeSet::new();
    let mut offers = BTreeSet::new();
    let mut event = "";
    let mut group = "";
    for r in rows {
        if r.attrs.len() != first.attrs.len()
            || r.attrs.len() > 12
            || r.gain.is_some() != train
            || [&r.event, &r.offer, &r.pin, &r.group, &r.arm, &r.permission]
                .iter()
                .any(|k| k.is_empty())
        {
            return Err("bad fields, arity or target availability".into());
        }
        if event != r.event {
            if !seen.insert(&r.event) {
                return Err("noncontiguous event".into());
            }
            event = &r.event;
            group = &r.group;
            offers.clear();
        }
        if group != r.group || !offers.insert(&r.offer) {
            return Err("event group or offer collision".into());
        }
    }
    Ok(())
}
fn plots(width: usize, mode: &str) -> Vec<Vec<usize>> {
    let mut v = vec![vec![]];
    if mode == "context" {
        for i in 0..width {
            v.push(vec![i])
        }
        for i in 0..width {
            for j in i + 1..width {
                v.push(vec![i, j])
            }
        }
    }
    v
}
type Cell<'a> = (&'a str, &'a str, &'a str, Vec<i64>);
fn cell<'a>(r: &'a Row, keys: &[usize]) -> Cell<'a> {
    (
        &r.pin,
        &r.permission,
        &r.arm,
        keys.iter().map(|&k| r.attrs[k]).collect(),
    )
}
#[derive(Default)]
struct Bin<'a> {
    total: f64,
    n: usize,
    groups: BTreeMap<&'a str, (f64, usize)>,
}
type Table<'a> = BTreeMap<Cell<'a>, Bin<'a>>;
fn table<'a>(rows: &'a [Row], keys: &[usize]) -> Table<'a> {
    let mut t = Table::new();
    for r in rows {
        let s = t.entry(cell(r, keys)).or_default();
        let v = r.gain.unwrap();
        let g = s.groups.entry(&r.group).or_default();
        g.0 += v;
        g.1 += 1;
        s.total += v;
        s.n += 1;
    }
    t
}
fn estimate(t: &Table<'_>, r: &Row, keys: &[usize], holdout: bool) -> Option<(f64, usize)> {
    let s = t.get(&cell(r, keys))?;
    let (sum, n) = if holdout {
        s.groups.get(r.group.as_str()).copied().unwrap_or_default()
    } else {
        (0., 0)
    };
    (s.n > n).then(|| ((s.total - sum) / (s.n - n) as f64, s.n - n))
}
fn choose(
    t: &Table<'_>,
    rows: &[Row],
    keys: &[usize],
    holdout: bool,
) -> (Option<usize>, &'static str) {
    let mut winner = None;
    let mut best = 0.;
    let mut tie = false;
    let mut known = false;
    for (i, r) in rows.iter().enumerate() {
        if let Some((v, _)) = estimate(t, r, keys, holdout) {
            known = true;
            if v > best + 1e-12 {
                winner = Some(i);
                best = v;
                tie = false;
            } else if winner.is_some() && (best - v).abs() <= 1e-12 {
                tie = true;
            }
        }
    }
    if tie {
        (None, "tie")
    } else if winner.is_some() {
        (winner, "positive")
    } else if known {
        (None, "nonpositive")
    } else {
        (None, "unsupported")
    }
}
pub(crate) fn fit(rows: &[Row], mode: &str) -> R<(Vec<Vec<usize>>, J)> {
    if !matches!(mode, "context" | "pooled") {
        return Err("mode".into());
    }
    validate(rows, true)?;
    let mut scores = vec![];
    let mut best = f64::NEG_INFINITY;
    let mut selected: Vec<Vec<usize>> = vec![];
    for keys in plots(rows[0].attrs.len(), mode) {
        let t = table(rows, &keys);
        let mut gain = 0.;
        let mut invoked = 0;
        for event in rows.chunk_by(|a, b| a.event == b.event) {
            if let Some(i) = choose(&t, event, &keys, true).0 {
                gain += event[i].gain.unwrap();
                invoked += 1;
            }
        }
        if !gain.is_finite() {
            return Err("nonfinite objective".into());
        }
        scores.push(json!({"keys":keys,"gain":gain,"invoked":invoked,"cells":t.len()}));
        if gain > best + 1e-12 {
            best = gain;
            selected.clear();
        }
        if (gain - best).abs() <= 1e-12 && selected.first().is_none_or(|v| v.len() == keys.len()) {
            selected.push(keys)
        }
    }
    let report = json!({"ok":true,"mode":mode,"selected":selected,"scores":scores,"offers":rows.len(),
    "groups":rows.iter().map(|r|&r.group).collect::<BTreeSet<_>>().len(),"scope":"direct_groups_only"});
    Ok((selected, report))
}
fn write(path: &Path, rows: &[Row], mode: &str) -> R<J> {
    let (sel, mut report) = fit(rows, mode)?;
    let mut edits = vec![Edit::PutNode(
        1,
        Body::new(
            mode,
            1,
            &[("keys", Value::Uint(rows[0].attrs.len() as u64))],
        )?,
    )];
    for (i, r) in rows.iter().enumerate() {
        let id = i as Id + 2;
        let mut props = vec![
            ("group", Value::Text(&r.group)),
            ("event", Value::Text(&r.event)),
            ("offer", Value::Text(&r.offer)),
            ("arm", Value::Text(&r.arm)),
            ("scope", Value::Text(&r.pin)),
            ("permission", Value::Text(&r.permission)),
            ("base", Value::Float(r.base)),
            ("gain", Value::Float(r.gain.unwrap())),
        ];
        let names: Vec<_> = (0..r.attrs.len()).map(|j| format!("a{j}")).collect();
        for (j, &x) in r.attrs.iter().enumerate() {
            props.push((&names[j], Value::Int(x)))
        }
        edits.push(Edit::PutNode(id, Body::new("offer", id, &props)?));
    }
    for (i, keys) in sel.iter().enumerate() {
        let id = rows.len() as Id + 2 + i as Id;
        let mask = keys.iter().fold(0u64, |m, k| m | (1 << k));
        edits.push(Edit::PutNode(
            id,
            Body::new("projection", id, &[("mask", Value::Uint(mask))])?,
        ));
    }
    let mut store = Store::new();
    let next = commit(&store, &[], &edits)?;
    let pin = next.clone().admit(&mut store)?;
    report["pin"] = json!(hex(pin));
    Repository::create(path, Durability::Device)?.publish("authority", &next, &[])?;
    Ok(report)
}
fn replay(path: &Path, pin: &str, queries: Option<Vec<Row>>) -> R<J> {
    let store = Repository::open(path, Durability::Device)?.load(Verify::Now)?;
    let g = reopen(&store, pin)?;
    let config = g.get(1)?.record;
    let Some(Value::Uint(width)) = config.get("keys") else {
        return Err("schema".into());
    };
    let mut rows = vec![];
    let mut saved = vec![];
    for node in g.nodes()? {
        let r = node.record;
        if node.id == 1 {
            continue;
        }
        if let Some(Value::Uint(mask)) = r.get("mask") {
            saved.push(
                (0..width as usize)
                    .filter(|k| mask & (1 << k) != 0)
                    .collect::<Vec<_>>(),
            );
            continue;
        }
        let text = |k| match r.get(k) {
            Some(Value::Text(v)) => Ok(v.to_owned()),
            _ => Err("text"),
        };
        let mut attrs = vec![];
        for j in 0..width {
            let Some(Value::Int(v)) = r.get(&format!("a{j}")) else {
                return Err("attribute".into());
            };
            attrs.push(v)
        }
        let (Some(Value::Float(base)), Some(Value::Float(y))) = (r.get("base"), r.get("gain"))
        else {
            return Err("value".into());
        };
        rows.push(Row {
            group: text("group")?,
            event: text("event")?,
            offer: text("offer")?,
            arm: text("arm")?,
            pin: text("scope")?,
            permission: text("permission")?,
            base,
            gain: Some(y),
            attrs,
        });
    }
    let (sel, mut report) = fit(&rows, config.label)?;
    if saved != sel {
        return Err("qualification changed".into());
    }
    report["pin"] = json!(pin);
    if let Some(q) = queries {
        report["events"] = events(&rows, &sel, width as usize, &q)?;
    }
    Ok(report)
}
pub(crate) fn events(rows: &[Row], sel: &[Vec<usize>], width: usize, q: &[Row]) -> R<J> {
    validate(q, false)?;
    if q[0].attrs.len() != width {
        return Err("attribute arity".into());
    }
    let train_groups: BTreeSet<_> = rows.iter().map(|r| &r.group).collect();
    let tables: Vec<_> = sel.iter().map(|k| table(rows, k)).collect();
    let mut events = vec![];
    for event in q.chunk_by(|a, b| a.event == b.event) {
        let mut votes = vec![];
        let mut decisions = BTreeSet::new();
        for (keys, t) in sel.iter().zip(&tables) {
            let (i, why) = choose(t, event, keys, false);
            let source = i.map(|j| &event[j].offer);
            decisions.insert(source);
            let offers: Vec<_> = event
                .iter()
                .map(|r| json!({"offer":r.offer,"estimate":estimate(t,r,keys,false)}))
                .collect();
            votes.push(json!({"keys":keys,"choice":source,"reason":why,"offers":offers}));
        }
        let choice = if decisions.len() == 1 {
            decisions.first().copied().flatten()
        } else {
            None
        };
        events.push(json!({"event":event[0].event,"choice":choice,"disagreement":decisions.len()>1,"votes":votes,"group_overlap":train_groups.contains(&event[0].group)}));
    }
    Ok(json!(events))
}
fn process(path: &Path, req: Request) -> R<J> {
    match req {
        Request::Fit { mode, rows } => {
            if path.exists() {
                return Err("exists".into());
            }
            write(path, &rows, &mode)
        }
        Request::Read { pin } => replay(path, &pin, None),
        Request::Predict { pin, rows } => replay(path, &pin, Some(rows)),
    }
}
fn main() -> R<()> {
    let db = std::env::args_os().nth(1).ok_or("authority PATH")?;
    for line in io::stdin().lock().lines() {
        let r = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&db), r));
        println!(
            "{}",
            r.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        )
    }
    Ok(())
}
