//! Scorer for opaque, previously exposed synthetic worlds. No model fitting.
use knotrail::{ordered2::*, Id, Pin};
use learn_trust::{self as policy, Action, Observation, Role};
use serde_json::{json, Value as J};
type R<T> = Result<T, Box<dyn std::error::Error>>;
const EP: Id = 90_000_000;
const POLICIES: [&str; 8] = [
    "never",
    "always",
    "last",
    "strict",
    "learn",
    "probe",
    "immediate",
    "impute",
];
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
fn edge(id: Id, target: Id, role: &str) -> R<EdgeDecl> {
    Ok(EdgeDecl {
        id,
        port: 0,
        target,
        weight: 1.,
        body: Body::new(role, id, &[])?,
    })
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let mut repo = Repository::open(std::path::Path::new(&a[1]), Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let original = repo.head("trust")?.unwrap();
    let pairs: J = serde_json::from_str(include_str!("../pairs.json"))?;
    // The learner sees a stream of indistinguishable requests. Assessments remain with the scorer.
    let mut edits = vec![Edit::PutNode(EP, Body::new("Episode", EP, &[])?)];
    let mut edges = vec![edge(EP, EP + 100, "Acquisition")?];
    edits.push(Edit::PutNode(
        EP + 100,
        Body::new(
            "OpaquePolicy",
            EP + 100,
            &[("source", Value::Text(pairs["source"].as_str().unwrap()))],
        )?,
    ));
    for i in 1..=32 {
        edits.push(Edit::PutNode(
            EP + i,
            Body::new(
                "Request",
                EP + i,
                &[("permit", Value::Int(6)), ("fee", Value::Int(1))],
            )?,
        ));
        edges.push(edge(EP + i, EP + i, "Request")?);
    }
    edits.push(Edit::SetRow(EP, edges));
    let c = commit(&store, &[original], &edits)?;
    let input = c.clone().admit(&mut store)?;
    let g = Graph::open(&store, input)?;
    let mut log = vec![];
    let mut report = json!({"trust":hex(original),"requests":hex(input)});
    let mut node = EP + 200;
    for scenario in [
        "broad", "shift", "rare", "uniform", "harmonic", "return", "mixed",
    ] {
        for (k, control) in ["uniform", "shared"].iter().enumerate() {
            for (idx, name) in POLICIES.iter().enumerate() {
                let rule = 5000 + idx as Id;
                let mut cur = policy::start(&g, rule, Role::Discovery, EP)?;
                let mut bits = 0.;
                let mut win = 0.;
                let mut loss = 0.;
                let mut actions = String::new();
                let mut audits = 0;
                let mut used = 0;
                let mut last = None;
                for j in 0..32 {
                    let q = EP + 1 + j as Id;
                    let d = policy::decide(&g, &cur, q)?;
                    let family = match scenario {
                        "return" => {
                            if (10..21).contains(&j) {
                                "shift"
                            } else {
                                "broad"
                            }
                        }
                        "mixed" => {
                            if j % 2 == 0 {
                                "broad"
                            } else {
                                "shift"
                            }
                        }
                        other => other,
                    };
                    let outcome = &pairs["worlds"][family][j];
                    let early = outcome[1][k].as_f64().unwrap();
                    let terminal = outcome[2][k].as_f64().unwrap();
                    let sign = if early > 0. {
                        Observation::Success
                    } else {
                        Observation::Failure
                    };
                    let (symbol, obs) = match d.action() {
                        Action::Decline => ('-', Observation::Idle),
                        Action::Use => {
                            bits += terminal;
                            win += terminal.max(0.);
                            loss += (-terminal).max(0.);
                            used += 1;
                            ('U', sign)
                        }
                        Action::Audit => {
                            audits += 1;
                            bits -= d.charged() as f64;
                            ('A', sign)
                        }
                    };
                    actions.push(symbol);
                    node += 1;
                    let mut fields = vec![
                        ("family", Value::Text(family)),
                        ("case", Value::Uint(100 + j as Id)),
                        ("control", Value::Text(control)),
                        (
                            "action",
                            Value::Text(match symbol {
                                'U' => "use",
                                'A' => "audit",
                                _ => "decline",
                            }),
                        ),
                        ("fee", Value::Int(d.charged())),
                    ];
                    if obs != Observation::Idle {
                        fields.push(("success", Value::Bool(early > 0.)))
                    }
                    log.push(Edit::PutNode(node, Body::new("Decision", node, &fields)?));
                    let mut uses = vec![
                        edge(node * 4, q, "request")?,
                        edge(node * 4 + 1, d.gate(), "gate")?,
                        edge(node * 4 + 2, rule, "policy")?,
                    ];
                    if let Some(n) = last {
                        uses.push(edge(node * 4 + 3, n, "previous")?)
                    }
                    log.push(Edit::SetRow(node, uses));
                    last = Some(node);
                    cur = policy::advance(&g, &d, obs)?;
                }
                report[scenario][control][name] = json!({"net":bits,"wins":win,"losses":loss,"actions":actions,"uses":used,"audits":audits});
            }
        }
    }
    let after = commit(&store, &[input], &log)?;
    if a[2] == "write" {
        repo.branch_at("transfer", original, &store)?;
        repo.publish("transfer", &c, &[])?;
        repo.publish("transfer", &after, &[])?;
    } else if a[2] != "check" {
        return Err("phase".into());
    }
    assert_eq!(repo.head("transfer")?, Some(after.pin()));
    report["receipt"] = json!(hex(after.pin()));
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
