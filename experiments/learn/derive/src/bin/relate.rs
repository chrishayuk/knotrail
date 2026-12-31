//! Stateless unsealed development control. All input pins are producer declarations.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    io::{self, BufRead},
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    event: String,
    group: String,
    subject: String,
    relation: String,
    result: String,
    count: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    id: String,
    subject: String,
    relation: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    producer_pin: String,
    contract: String,
    records: Vec<Record>,
    queries: Vec<Query>,
    withhold: Vec<String>,
}
#[derive(Default)]
struct Counts<'a> {
    mass: Map<&'a str, f64>,
    ids: Vec<&'a str>,
}
fn assess(p: &Panel) -> Result<Value, &'static str> {
    if p.contract != "relate-v1" || p.producer_pin.is_empty() {
        return Err("scope");
    }
    let mut seen = Set::new();
    let cut = p.withhold.iter().collect::<Set<_>>();
    let mut data: Map<&str, Map<&str, Counts>> = Map::new();
    for r in &p.records {
        if [&r.event, &r.subject, &r.relation, &r.group, &r.result]
            .iter()
            .any(|s| s.is_empty())
            || !seen.insert(&r.event)
            || r.count == 0
        {
            return Err("invalid event");
        }
        if !cut.contains(&r.event) {
            let c = data
                .entry(&r.subject)
                .or_default()
                .entry(&r.relation)
                .or_default();
            c.ids.push(&r.event);
            *c.mass.entry(&r.result).or_default() += f64::from(r.count);
        }
    }
    if cut.len() != p.withhold.len() || !cut.is_subset(&seen) {
        return Err("invalid withdrawal");
    }
    for c in data.values_mut().flat_map(|x| x.values_mut()) {
        let sum = c.mass.values().sum::<f64>();
        c.mass.values_mut().for_each(|v| *v /= sum);
        c.ids.sort_unstable();
    }
    let mut rows = Vec::new();
    let mut ids = Set::new();
    for q in &p.queries {
        if q.subject.is_empty() || q.id.is_empty() || q.relation.is_empty() || !ids.insert(&q.id) {
            return Err("invalid query");
        }
        let mut mass: Map<&str, f64> = Map::new();
        let mut donors = Vec::new();
        let mut witnesses = Set::<&str>::new();
        let mut source = "none";
        if let Some(profile) = data.get(q.subject.as_str()) {
            if let Some(c) = profile.get(q.relation.as_str()) {
                source = "direct";
                mass = c.mass.clone();
                witnesses.extend(c.ids.iter().copied());
            } else {
                for (key, other) in &data {
                    let Some(target) = other.get(q.relation.as_str()) else {
                        continue;
                    };
                    let union = profile
                        .keys()
                        .chain(other.keys())
                        .copied()
                        .filter(|&r| r != q.relation)
                        .collect::<Set<_>>();
                    let overlap = profile
                        .iter()
                        .filter_map(|(k, a)| {
                            other.get(k).map(|b| {
                                a.mass
                                    .iter()
                                    .map(|(r, x)| x.min(*b.mass.get(r).unwrap_or(&0.)))
                                    .sum::<f64>()
                            })
                        })
                        .sum::<f64>();
                    if overlap <= 0. {
                        continue;
                    }
                    let weight = overlap / union.len() as f64;
                    source = "transfer";
                    for c in profile.values().chain(other.values()) {
                        witnesses.extend(c.ids.iter().copied())
                    }
                    for (&k, v) in &target.mass {
                        *mass.entry(k).or_default() += weight * v
                    }
                    donors.push(json!({"subject":key,"weight":weight,"target_events":target.ids}));
                }
                let sum = mass.values().sum::<f64>();
                mass.values_mut().for_each(|v| *v /= sum);
            }
        }
        let peak = mass.values().copied().fold(0., f64::max);
        let leaders = mass
            .iter()
            .filter(|(_, v)| peak - **v <= 1e-12)
            .map(|(k, _)| k)
            .collect::<Vec<_>>();
        let selected = if leaders.len() == 1 {
            Some(leaders[0])
        } else {
            None
        };
        rows.push(json!({"id":q.id,"source":source,"donors":donors,"witnesses":witnesses,"mass":mass,"selected":selected,"tie":leaders.len()>1}));
    }
    Ok(
        json!({"ok":true,"contract":p.contract,"producer_pin":p.producer_pin,"withhold":p.withhold,"rows":rows}),
    )
}
fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let answer = serde_json::from_str(&line?)
            .map_err(|_| "schema")
            .and_then(|p| assess(&p));
        println!(
            "{}",
            answer.unwrap_or_else(|e| json!({"ok":false,"error":e}))
        );
    }
    Ok(())
}
