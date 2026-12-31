//! Unsealed, bounded traversal proposals. No outcomes, domain vocabulary or fit.
//! The authority study consumes paired consequences in a separate process.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    io::{self, BufRead, Read},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    root: u32,
    donors: [u32; 2],
    // Event, subject, relation, endpoint, observation count.
    edges: Vec<[u32; 5]>,
    withhold: Vec<u32>,
    // Optional inherited first read and comparison polarity.
    parent: Option<(u32, bool)>,
    table: Vec<u32>,
}
type Answer<T> = Result<T, &'static str>;
#[derive(Default)]
struct Profile {
    cells: Map<u32, usize>,
    events: Set<u32>,
}
fn read(case: &Case, subject: u32, path: &[u32], cut: &Set<u32>) -> Answer<Profile> {
    let mut current = Profile::default();
    current.cells.insert(subject, 1);
    for &relation in path {
        let mut next = Profile::default();
        for &[id, s, r, v, n] in &case.edges {
            if r != relation || cut.contains(&id) {
                continue;
            }
            if let Some(&weight) = current.cells.get(&s) {
                let c = next.cells.entry(v).or_default();
                *c += weight * n as usize;
                if *c > 10 {
                    return Err("operand bound");
                }
                next.events.insert(id);
            }
        }
        next.events.extend(current.events);
        current = next;
    }
    Ok(current)
}
fn run(c: Case) -> Answer<Value> {
    if c.id.is_empty()
        || c.edges.len() > 128
        || c.table.len() != 121
        || c.table.iter().any(|&x| x > 100)
        || Set::from([c.root, c.donors[0], c.donors[1]]).len() != 3
    {
        return Err("scope");
    }
    let mut events = Set::new();
    let mut relations = Set::new();
    for &[id, _, r, _, n] in &c.edges {
        if !events.insert(id) || !(1..=10).contains(&n) {
            return Err("event");
        }
        relations.insert(r);
    }
    let cut: Set<_> = c.withhold.iter().copied().collect();
    if !cut.is_subset(&events) || cut.len() != c.withhold.len() || relations.len() > 12 {
        return Err("scope");
    }
    let mut offers = Vec::new();
    for r in relations {
        let path = if let Some((first, _)) = c.parent {
            vec![first, r]
        } else {
            vec![r]
        };
        let source = read(&c, c.root, &path, &cut)?;
        let mut scores = [0u32; 2];
        let mut witnesses = source.events.clone();
        let mut complete = !source.cells.is_empty();
        for (i, &d) in c.donors.iter().enumerate() {
            let other = read(&c, d, &path, &cut)?;
            complete &= !other.cells.is_empty();
            witnesses.extend(other.events);
            for (key, &x) in &source.cells {
                scores[i] += c.table[11 * x + other.cells.get(key).copied().unwrap_or_default()];
            }
        }
        for reverse in [false, true] {
            if c.parent.is_some_and(|(_, sign)| sign != reverse) {
                continue;
            }
            let (choice, reason) = if !complete {
                (None, "incomplete")
            } else if scores[0] == scores[1] {
                (None, "tie")
            } else {
                (
                    Some(usize::from((scores[1] > scores[0]) ^ reverse)),
                    "unique",
                )
            };
            offers.push(json!({"path":path,"reverse":reverse,"scores":scores,"choice":choice,"reason":reason,"events":witnesses}));
        }
    }
    Ok(json!({"ok":true,"id":c.id,"offers":offers}))
}
fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    for _ in 0..8192 {
        let mut line = Vec::new();
        if input.by_ref().take(65537).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.len() > 65536 {
            println!("{}", json!({"ok":false,"reason":"wire bound"}));
            break;
        }
        let res = serde_json::from_slice(&line)
            .map_err(|_| "schema")
            .and_then(run);
        println!("{}", res.unwrap_or_else(|e| json!({"ok":false,"reason":e})));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn case() -> Case {
        Case {
            id: "q".into(),
            root: 1,
            donors: [2, 3],
            edges: vec![
                [1, 1, 1, 4, 1],
                [2, 2, 1, 5, 1],
                [3, 3, 1, 6, 1],
                [4, 4, 2, 7, 1],
                [5, 5, 2, 7, 1],
                [6, 6, 2, 8, 1],
            ],
            withhold: vec![],
            parent: Some((1, false)),
            table: (0..121).map(|i| (i / 11) * (i % 11)).collect(),
        }
    }
    #[test]
    fn distinct_bridges_and_cuts() {
        let a = run(case()).unwrap();
        assert_eq!(a["offers"][1]["choice"], 0);
        assert_eq!(a["offers"][1]["events"], json!([1, 2, 3, 4, 5, 6]));
        let mut c = case();
        c.withhold.push(4);
        assert_eq!(run(c).unwrap()["offers"][1]["reason"], "incomplete");
        let mut c = case();
        c.edges[5][3] = 7;
        assert_eq!(run(c).unwrap()["offers"][1]["reason"], "tie");
        assert_eq!(run(case()).unwrap(), a);
    }
    #[test]
    fn deny_leakage_and_exhaustion() {
        let mut c = case();
        c.edges[0][4] = 10;
        c.edges[3][4] = 2;
        assert_eq!(run(c).unwrap_err(), "operand bound");
        let mut c = case();
        c.withhold.push(7);
        assert!(run(c).is_err());
        assert!(serde_json::from_str::<Case>(
            r#"{"id":"x","root":1,"donors":[2,3],"edges":[],"withhold":[],"table":[],"truth":1}"#
        )
        .is_err());
    }
}
