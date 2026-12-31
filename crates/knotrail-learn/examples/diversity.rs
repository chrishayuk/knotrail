//! Audit original INVENT-006 receipts outside the library.
use knotrail_learn::{
    diversity::{compare, Authority, Catalogue, Overlap},
    evidence::Definition,
    Result,
};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
struct Study {
    tasks: Vec<String>,
    arms: BTreeMap<String, Arm>,
    shuffled: Vec<Arm>,
}

#[derive(Deserialize)]
struct Arm {
    ok: bool,
    available: Vec<u64>,
    granted: Vec<u64>,
    total: usize,
    fits: Vec<bool>,
    receipts: Vec<Receipt>,
    fingerprint: String,
}

#[derive(Deserialize)]
struct Receipt {
    definition: u64,
    added: usize,
    stats: Stats,
}
#[derive(Deserialize, PartialEq, Debug)]
struct Stats {
    candidates: u64,
    visits: u64,
    fitted: u64,
    total: u64,
}

#[derive(Deserialize)]
struct Future {
    original: Original,
    scope: Vec<Scope>,
    cut: u64,
    before: usize,
    restored: bool,
}
#[derive(Deserialize)]
struct Original {
    pin: String,
    root: u64,
    reachable: Vec<u64>,
}
#[derive(Deserialize)]
struct Scope {
    source: String,
    population: String,
    budget: String,
    matched: Coverage,
}
#[derive(Deserialize)]
struct Coverage {
    equal: usize,
    lost_coverage: usize,
}

fn read<T: serde::de::DeserializeOwned>(dir: &Path, file: &str, sha: &str) -> T {
    let bytes = std::fs::read(dir.join(file)).expect("original receipt");
    let actual: String = knotrail::pin(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(actual, sha, "unexpected receipt {file}");
    serde_json::from_slice(&bytes).unwrap()
}

fn catalogue(graph: &Original, arm: &Arm, tasks: &[String], order: &str) -> Catalogue {
    assert!(arm.ok);
    assert_eq!(arm.fits.len(), tasks.len());
    let revision =
        std::array::from_fn(|i| u8::from_str_radix(&graph.pin[i * 2..i * 2 + 2], 16).unwrap());
    let def = |node| {
        assert!(graph.reachable.contains(&node));
        Definition { revision, node }
    };
    let mut definitions: BTreeMap<_, _> = arm
        .available
        .iter()
        .map(|&node| {
            (
                def(node),
                Authority {
                    execute: None,
                    promotion: None,
                },
            )
        })
        .collect();
    assert_eq!(definitions.len(), arm.available.len());
    assert_eq!(arm.granted.len(), arm.receipts.len());
    for (&id, r) in arm.granted.iter().zip(&arm.receipts) {
        assert_eq!(id, r.definition);
        let grant = &mut definitions.get_mut(&def(id)).unwrap().promotion;
        assert!(grant.replace(r.stats.candidates).is_none());
    }
    assert_eq!(
        arm.total,
        arm.receipts.iter().map(|r| r.added).sum::<usize>()
    );
    Catalogue {
        root: def(graph.root),
        definitions,
        signatures: arm.total,
        protocol: order.into(),
        population: "INVENT-006 offspring, 38 ordered tasks on 0..6 squared".into(),
        unit: "candidate evaluations".into(),
        matches: tasks
            .iter()
            .cloned()
            .zip(arm.fits.iter().copied().map(Some))
            .collect(),
    }
}

fn main() -> Result<()> {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("Supply the original INVENT-006 results directory.");
        return Ok(());
    };
    let dir = Path::new(&path);
    let study: Study = read(
        dir,
        "offspring.json",
        "0ef032d1691da019b0ae76b00b0c079418c77a4ac5aa16bf65d3de4c7c27fc97",
    );
    let futures: BTreeMap<String, Future> = read(
        dir,
        "futures.json",
        "6edfefcb9ca8a3c9a827337ce3450455be5b5383953d6bac824e411fa75c55cc",
    );
    // Execution cuts have only aggregate receipts. Do not manufacture case IDs.
    for name in ["single", "reuse", "fixed"] {
        let f = &futures[name];
        let s = &f.scope[0];
        assert!(f.restored && f.original.reachable.contains(&f.cut));
        assert_eq!(s.source, f.original.pin);
        assert_eq!(s.matched.equal + s.matched.lost_coverage, f.before);
        println!(
            "{name} cut {} at {} | {} | {} | retained {} lost {}",
            f.cut, s.source, s.population, s.budget, s.matched.equal, s.matched.lost_coverage
        );
    }
    let arms = &study.arms;
    assert_eq!(arms["positive"].fingerprint, arms["shared"].fingerprint);
    assert_eq!(arms["split"].fingerprint, arms["fixed"].fingerprint);
    // The full run independently enumerates each granted helper, then merges.
    for (i, key) in ["positive", "negative"].into_iter().enumerate() {
        assert_eq!(arms[key].receipts[0].stats, arms["split"].receipts[i].stats);
    }
    let build = |key: &str| {
        let source = match key {
            "shared" => "reuse",
            "fixed" => "fixed",
            _ => "single",
        };
        catalogue(
            &futures[source].original,
            &arms[key],
            &study.tasks,
            "original",
        )
    };
    let (a, b, both) = (build("positive"), build("negative"), build("split"));
    let full = compare(&a, &b, Some(&both))?;
    assert_eq!(
        full.overlap,
        Some(Overlap {
            budget: 831648,
            left_only: 211,
            shared: 254,
            right_only: 309
        })
    );
    println!("Full catalogues {:?} at {:?}", full.overlap, full.budgets);
    let show = |name: &str, c: &Catalogue| -> Result<()> {
        let m = compare(&a, c, None)?;
        println!(
            "{name} evaluations {} signatures {} common {} gained {} lost {}",
            m.budgets[1], c.signatures, m.common_matches, m.tasks.improved, m.tasks.degraded
        );
        Ok(())
    };
    for name in ["positive", "negative", "shared", "split", "fixed", "equal"] {
        show(name, &build(name))?;
    }
    for (i, arm) in study.shuffled.iter().enumerate() {
        let order = format!("shuffled-{}", i + 1);
        show(
            &order,
            &catalogue(&futures["single"].original, arm, &study.tasks, &order),
        )?;
    }
    Ok(())
}
