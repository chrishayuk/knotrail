//! Independent read-only audit of public synthetic intervention observations.
//! The source supplies final choices and paired bits. No new selection policy.
use knotrail::{ordered2::*, Id};
use knotrail_learn::{
    evidence::{Independence, Permissions},
    history::{Decision as D, Evidence, History, Investigation, Submission},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
struct Pair {
    group: String,
    producer: String,
    control: String,
    ancestry: String,
    scorer: String,
    partition: String,
    key: String,
    family: u64,
    origin: String,
    enabled_bits: f64,
    withheld_bits: f64,
    gain: f64,
    fit_gain: f64,
}
fn main() -> R<()> {
    let mut rows: BTreeMap<String, Vec<Pair>> = BTreeMap::new();
    let mut origins = BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let x: Pair = serde_json::from_str(&line?)?;
        assert_eq!(x.partition, "future");
        assert!(origins.insert(x.origin.clone()));
        assert!((x.withheld_bits - x.enabled_bits - x.gain).abs() < 1e-9);
        rows.entry(x.group.clone()).or_default().push(x);
    }
    assert_eq!(rows.len(), 384);
    let mut edits = vec![];
    let mut acquisitions = vec![];
    let mut checks = vec![];
    for (index, v) in rows.values().enumerate() {
        let i = index as Id;
        let first = &v[0];
        assert_eq!(v.len(), 24);
        let subject = i + 1;
        let family = i + 1001;
        let a = 20000 + i;
        let q = 30000 + i;
        edits.push(Edit::PutNode(
            subject,
            Body::new(
                "candidate",
                subject,
                &[
                    ("key", Value::Text(&first.key)),
                    ("producer", Value::Text(&first.producer)),
                    ("control", Value::Text(&first.control)),
                    ("scorer", Value::Text(&first.scorer)),
                ],
            )?,
        ));
        edits.push(Edit::PutNode(
            family,
            Body::new(
                "screen",
                family,
                &[
                    ("group", Value::Text(&first.group)),
                    ("rule", Value::Text(&first.ancestry)),
                    ("gain", Value::Float(first.fit_gain)),
                ],
            )?,
        ));
        let mut evidence = vec![];
        for (j, r) in v.iter().enumerate() {
            assert!(
                r.family == first.family
                    && r.key == first.key
                    && r.control == first.control
                    && r.producer == first.producer
                    && r.scorer == first.scorer
                    && r.fit_gain == first.fit_gain
                    && r.ancestry == first.ancestry
            );
            let id = 50000 + 24 * i + j as Id;
            edits.push(Edit::PutNode(
                id,
                Body::new(
                    "outcome",
                    id,
                    &[
                        ("enabled", Value::Float(r.enabled_bits)),
                        ("withheld", Value::Float(r.withheld_bits)),
                        ("delta", Value::Float(r.gain)),
                    ],
                )?,
            ));
            evidence.push(Evidence {
                node: id,
                group: Some(r.origin.clone()),
            });
        }
        acquisitions.push(Submission {
            id: a,
            first_edge: 100 * a,
            investigation: Some(Investigation {
                family,
                candidates: first.family,
                round: None,
            }),
            evidence_from: None,
            decision: D::Acquire {
                subject,
                evidence: vec![Evidence {
                    node: family,
                    group: None,
                }],
                parents: vec![],
                offers: vec![subject],
                complete: false,
                reason: "highest observed gain from reported screen, unlisted rivals".into(),
            },
        });
        checks.push(Submission {
            id: q,
            first_edge: 100 * q,
            investigation: None,
            evidence_from: None,
            decision: D::Qualify {
                acquisition: a,
                scope: "replay_only".into(),
                evidence,
                complete: true,
                permissions: Permissions::default(),
                reason: "measurement only, no operational grant".into(),
            },
        });
    }
    let mut store = Store::new();
    let p = commit(&store, &[], &edits)?.admit(&mut store)?;
    let mut h = History::open(&store, p)?;
    for batch in [&acquisitions, &checks] {
        let p = h.append_batch(&store, batch)?.admit(&mut store)?;
        h.advance(&store, p)?;
    }
    let pin = h.head();
    let seg = compact(&store, &[pin], 1024)?;
    drop(h);
    drop(store);
    let mut s = Store::new();
    s.attach(seg.bytes(), seg.pin(), Verify::Now)?;
    let h = History::open(&s, pin)?;
    let g = Graph::open(&s, pin)?;
    let mut candidates = 0;
    let mut gain = 0.;
    let mut loss = 0.;
    let mut neutral = 0;
    for pair in &acquisitions {
        let i = h.get(pair.id).unwrap().investigation.unwrap();
        assert_eq!(Some(i), pair.investigation);
        assert!(i.round.is_none());
        candidates += i.candidates;
    }
    for pair in &checks {
        assert_eq!(h.independence(pair.id)?, Independence::Unknown);
        let d = History::inspect(&g, pair.id)?;
        assert_eq!(d, *pair);
        let D::Qualify { evidence, .. } = d.decision else {
            unreachable!()
        };
        for e in evidence {
            let r = g.get(e.node)?.record;
            let Some(Value::Float(v)) = r.get("delta") else {
                unreachable!()
            };
            if v > 0. {
                gain += v
            } else if v < 0. {
                loss -= v
            } else {
                neutral += 1;
            }
        }
    }
    println!(
        "{}",
        json!({"screens":acquisitions.len(),"reported_candidates":candidates,"observations":origins.len(),"neutral":neutral,"gross_gain":gain,"gross_loss":loss,"unknown_ancestry":checks.len(),"published_grants":0,"pin":pin.iter().map(|n|format!("{n:02x}")).collect::<String>()})
    );
    Ok(())
}
