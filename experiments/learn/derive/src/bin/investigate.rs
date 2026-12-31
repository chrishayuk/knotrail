//! Finite experiment. A row is the extension of one supplied computation.
//! Targets of unobserved probes are never admitted by the protocol.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Observation = (usize, i64);
const BRANCH: &str = "investigate";
const H: Id = 10_000;
const E: Id = 100_000;
const L: Id = 200_000;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    rows: Vec<Vec<i64>>,
    costs: Vec<u32>,
    observations: Vec<Observation>,
    budget: u32,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Mutation {
    Fit {
        panel: Panel,
    },
    Read {
        pin: String,
    },
    Append {
        pin: String,
        observation: Observation,
    },
    Withdraw {
        pin: String,
        occurrence: usize,
    },
    Restore {
        pin: String,
        occurrence: usize,
    },
}
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}

impl Panel {
    fn assess(&self, active: &[bool]) -> Result<J> {
        let n = self.costs.len();
        if !(1..=2048).contains(&n)
            || !(1..=4096).contains(&self.rows.len())
            || self.rows.iter().any(|r| r.len() != n)
            || self.observations.len() > 4096
            || self.observations.iter().any(|&(q, _)| q >= n)
            || active.len() != self.observations.len()
        {
            return Err("invalid panel".into());
        }
        let mut ids: Vec<_> = (0..self.rows.len()).collect();
        let mut tests = 0;
        let mut challenged = vec![];
        for (i, &(q, y)) in self.observations.iter().enumerate() {
            if active[i] {
                tests += ids.len();
                let before = ids.len();
                ids.retain(|&h| self.rows[h][q] == y);
                if before > ids.len() {
                    challenged.push((i, before - ids.len()));
                }
            }
        }
        let mut ranked = vec![];
        let mut agreement = vec![None; n];
        let mut accessible = false;
        let supported = active.contains(&true);
        for (q, &cost) in self.costs.iter().enumerate() {
            let mut counts = BTreeMap::new();
            for &h in &ids {
                *counts.entry(self.rows[h][q]).or_insert(0usize) += 1;
            }
            if counts.len() == 1 && supported {
                agreement[q] = counts.keys().next().copied();
            }
            if counts.len() > 1 && cost > 0 {
                accessible = true;
                let separated =
                    (ids.len().pow(2) - counts.values().map(|k| k * k).sum::<usize>()) / 2;
                if cost <= self.budget {
                    ranked.push((q, cost, separated as u64));
                }
            }
        }
        // Exact rational comparison, cheaper then earlier on ties.
        ranked.sort_by(|a, b| {
            (b.2 * a.1 as u64)
                .cmp(&(a.2 * b.1 as u64))
                .then(a.1.cmp(&b.1))
                .then(a.0.cmp(&b.0))
        });
        let state = match ids.len() {
            0 => "contradicted",
            1 if supported => "established",
            _ if !accessible || !supported => "underdetermined",
            _ => "provisional",
        };
        let stop = if ids.is_empty() {
            "contradiction"
        } else if ids.len() == 1 && supported {
            "identified"
        } else if !accessible {
            "no_distinguishing_probe"
        } else if ranked.is_empty() {
            "budget"
        } else {
            "investigate"
        };
        Ok(
            json!({"ok":true,"state":state,"stop":stop,"survivors":ids,"rejections":challenged,"agreement":agreement,
       "next":ranked.first().map(|r|r.0),"ranking":ranked,"work":{"checks":tests,"reads":n*ids.len()},
       "active":active,"remaining":self.budget}),
        )
    }
    fn edits(&self, active: &[bool]) -> Result<Vec<Edit>> {
        let result = self.assess(active)?;
        let available = result["survivors"].as_array().unwrap();
        let mut edits = vec![Edit::PutNode(
            1,
            Body::new(
                "investigation",
                1,
                &[
                    ("budget", Value::Uint(self.budget.into())),
                    ("status", Value::Text(result["state"].as_str().unwrap())),
                ],
            )?,
        )];
        for (q, &cost) in self.costs.iter().enumerate() {
            let id = 2 + q as Id;
            edits.push(Edit::PutNode(
                id,
                Body::new("probe", id, &[("cost", Value::Uint(cost.into()))])?,
            ));
        }
        let keys: Vec<_> = (0..self.costs.len()).map(|i| format!("p{i:04}")).collect();
        for (h, r) in self.rows.iter().enumerate() {
            let id = H + h as Id;
            let mut props: Vec<_> = keys
                .iter()
                .zip(r)
                .map(|(k, v)| (k.as_str(), Value::Int(*v)))
                .collect();
            props.push((
                "eligible",
                Value::Bool(
                    available
                        .binary_search_by_key(&(h as u64), |v| v.as_u64().unwrap())
                        .is_ok(),
                ),
            ));
            edits.push(Edit::PutNode(id, Body::new("candidate", id, &props)?));
        }
        for (i, &(q, y)) in self.observations.iter().enumerate() {
            let id = E + i as Id;
            edits.push(Edit::PutNode(
                id,
                Body::new(
                    "evidence",
                    id,
                    &[("value", Value::Int(y)), ("active", Value::Bool(active[i]))],
                )?,
            ));
            let link = L + i as Id;
            edits.push(Edit::SetRow(
                id,
                vec![EdgeDecl {
                    id: link,
                    target: 2 + q as Id,
                    port: 0,
                    weight: 1.,
                    body: Body::new("observed", link, &[])?,
                }],
            ));
        }
        Ok(edits)
    }
}
fn load(g: &Graph<'_>) -> Result<(Panel, Vec<bool>)> {
    let mut p = Panel {
        budget: 0,
        rows: vec![],
        costs: vec![],
        observations: vec![],
    };
    let mut active = vec![];
    let mut stored = vec![];
    let mut status = None;
    for node in g.nodes()? {
        let r = node.record;
        match r.label {
            "investigation" => {
                if let (Some(Value::Uint(b)), Some(Value::Text(s))) =
                    (r.get("budget"), r.get("status"))
                {
                    p.budget = b.try_into()?;
                    status = Some(s.to_owned());
                } else {
                    return Err("bad policy".into());
                }
            }
            "probe" => {
                if let Some(Value::Uint(v)) = r.get("cost") {
                    p.costs.push(v.try_into()?)
                } else {
                    return Err("bad cost".into());
                }
            }
            "candidate" => {
                let mut row = vec![];
                for q in 0..p.costs.len() {
                    if let Some(Value::Int(v)) = r.get(&format!("p{q:04}")) {
                        row.push(v)
                    } else {
                        return Err("bad response".into());
                    }
                }
                if r.get("eligible") == Some(Value::Bool(true)) {
                    stored.push(p.rows.len());
                }
                p.rows.push(row);
            }
            "evidence" => {
                if let (Some(Value::Int(y)), Some(Value::Bool(on))) =
                    (r.get("value"), r.get("active"))
                {
                    let target = g.edge(L + node.id - E)?.target;
                    p.observations
                        .push((target.checked_sub(2).ok_or("bad probe")? as usize, y));
                    active.push(on);
                } else {
                    return Err("bad observation".into());
                }
            }
            _ => return Err("unknown record".into()),
        }
    }
    let result = p.assess(&active)?;
    if result["survivors"] != json!(stored) || result["state"] != json!(status) {
        return Err("qualification mismatch".into());
    }
    Ok((p, active))
}
fn receipt(g: &Graph<'_>) -> Result<J> {
    let (p, active) = load(g)?;
    let mut r = p.assess(&active)?;
    r["pin"] = json!(hex(g.commit()));
    r["content"] = json!(hex(g.state()));
    r["observations"] = json!(p.observations);
    Ok(r)
}
fn process(path: &Path, m: Mutation) -> Result<J> {
    let mut file = None;
    let mut store = if matches!(m, Mutation::Fit { .. }) {
        if path.exists() {
            return Err("exists".into());
        }
        Store::new()
    } else {
        let f = Repository::open(path, Durability::Device)?;
        let s = f.load(Verify::Now)?;
        file = Some(f);
        s
    };
    let (parent, p, active) = match m {
        Mutation::Fit { panel } => {
            let a = vec![true; panel.observations.len()];
            (None, panel, a)
        }
        Mutation::Read { pin } => return receipt(&reopen(&store, &pin)?),
        _ => {
            let pin = match &m {
                Mutation::Append { pin, .. }
                | Mutation::Withdraw { pin, .. }
                | Mutation::Restore { pin, .. } => pin,
                _ => unreachable!(),
            };
            let g = reopen(&store, pin)?;
            if file.as_ref().unwrap().head(BRANCH)? != Some(g.commit()) {
                return Err("stale parent".into());
            }
            let (mut p, mut a) = load(&g)?;
            match m {
                Mutation::Append {
                    observation: (q, y),
                    ..
                } => {
                    let cost = *p.costs.get(q).ok_or("unknown probe")?;
                    if cost == 0 || cost > p.budget {
                        return Err("outside budget or forbidden".into());
                    }
                    p.budget -= cost;
                    p.observations.push((q, y));
                    a.push(true);
                }
                Mutation::Withdraw { occurrence, .. } | Mutation::Restore { occurrence, .. } => {
                    let on = matches!(m, Mutation::Restore { .. });
                    let x = a.get_mut(occurrence).ok_or("unknown occurrence")?;
                    if *x == on {
                        return Err("no change".into());
                    }
                    *x = on;
                }
                _ => unreachable!(),
            }
            (Some(g.commit()), p, a)
        }
    };
    let next = commit(&store, parent.as_slice(), &p.edits(&active)?)?;
    let current = next.clone().admit(&mut store)?;
    let result = receipt(&reopen(&store, &hex(current))?)?;
    let mut f = match file {
        Some(f) => f,
        None => Repository::create(path, Durability::Device)?,
    };
    f.publish(BRANCH, &next, &[])?;
    Ok(result)
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1);
    for line in io::stdin().lock().lines() {
        let line = line?;
        let r = if let Some(path) = &path {
            serde_json::from_str(&line)
                .map_err(Into::into)
                .and_then(|m| process(Path::new(path), m))
        } else {
            serde_json::from_str::<Panel>(&line)
                .map_err(Into::into)
                .and_then(|p| p.assess(&vec![true; p.observations.len()]))
        };
        println!(
            "{}",
            r.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "invent/timing.rs"]
mod timing;
