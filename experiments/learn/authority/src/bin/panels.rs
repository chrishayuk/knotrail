//! Synthetic two-context challenge on frozen public BENCH-060 responses.
//! Rows are supplied programs. The only extension is an ordered choice.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::{
    evidence::{Independence, Permissions},
    history::{Decision as D, Evidence, History},
};
use serde::Deserialize;
use serde_json::json;
use std::{io, path::Path};
type R<T> = Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    rows: Vec<Vec<i64>>,
    costs: Vec<usize>,
    observations: Vec<(usize, i64)>,
}
fn put(id: Id, label: &str, p: &[(&str, Value<'_>)]) -> R<Edit> {
    Ok(Edit::PutNode(id, Body::new(label, id, p)?))
}
fn publish(f: &mut Repository, s: &mut Store, c: Commit) -> R<Pin> {
    let p = c.clone().admit(s)?;
    f.publish("audit", &c, &[])?;
    Ok(p)
}
fn event(f: &mut Repository, s: &mut Store, p: Pin, id: Id, d: D) -> R<Pin> {
    let c = History::open(s, p)?.append(s, id, 1000 * id, &d)?;
    publish(f, s, c)
}
fn qualify(a: Id, evidence: Vec<Evidence>, execute: bool, promote: bool, reason: &str) -> D {
    D::Qualify {
        acquisition: a,
        evidence,
        complete: true,
        scope: "public_table".into(),
        permissions: Permissions { execute, promote },
        reason: reason.into(),
    }
}
fn proof(i: usize, node: Id) -> Evidence {
    Evidence {
        node,
        group: Some(format!("probe_{i}")),
    }
}
fn fit(f: &mut Repository, panel: Panel) -> R<()> {
    let mut s = f.load(Verify::Now)?;
    let keys: Vec<_> = panel
        .costs
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (*c > 0).then_some(i))
        .collect();
    let (train, check) = keys.split_at(3 * keys.len() / 4);
    let rows: Vec<_> = panel
        .rows
        .iter()
        .filter(|r| panel.observations.iter().all(|(i, y)| r[*i] == *y))
        .collect();
    let n = rows.len();
    let matches = |i: usize, j: usize| train.iter().all(|&q| rows[i][q] == rows[j][q]);
    let first = |i| (0..n).find(|&j| matches(i, j)).unwrap();
    let mut extended = 0;
    let mut exact = 0;
    let mut pooled = 0;
    let mut shifted = 0;
    let mut roots = None;
    // Every simulated source pair including identical ones. No hidden row.
    for a in 0..n {
        for b in 0..n {
            let left = first(a);
            let right = first(b);
            if left != right {
                extended += 1;
                roots.get_or_insert([a, b]);
            }
            let fallback = (0..n)
                .min_by_key(|&c| {
                    [a, b]
                        .into_iter()
                        .map(|i| train.iter().filter(|&&q| rows[i][q] != rows[c][q]).count())
                        .sum::<usize>()
                })
                .unwrap();
            for (truth, choice, reverse) in [(a, left, right), (b, right, left)] {
                for &q in check {
                    let y = rows[truth][q];
                    exact += usize::from(rows[choice][q] == y);
                    pooled += usize::from(rows[fallback][q] == y);
                    shifted += usize::from(rows[reverse][q] == y);
                }
            }
        }
    }
    let sources = roots.ok_or("no differing teaching pair")?;
    let mut edits = vec![];
    let mut inputs = vec![];
    for (i, &row) in rows.iter().enumerate() {
        let names: Vec<_> = keys.iter().map(|q| format!("v{q}")).collect();
        let props: Vec<_> = names
            .iter()
            .zip(&keys)
            .map(|(k, &q)| (k.as_str(), Value::Int(row[q])))
            .collect();
        edits.push(put(i as Id + 1, "lookup", &props)?);
    }
    for (i, y) in panel.observations {
        let id = 100 + i as Id;
        edits.push(put(
            id,
            "seed",
            &[("probe", Value::Uint(i as Id)), ("outcome", Value::Int(y))],
        )?);
        inputs.push(proof(i, id))
    }
    let mut training = vec![];
    for (k, source) in sources.into_iter().enumerate() {
        for &q in train {
            let id = 500 + 100 * k as Id + q as Id;
            edits.push(put(
                id,
                "train",
                &[
                    ("port", Value::Uint(k as Id)),
                    ("probe", Value::Uint(q as Id)),
                    ("outcome", Value::Int(rows[source][q])),
                ],
            )?);
            training.push(proof(q, id));
        }
    }
    let mut p = publish(f, &mut s, commit(&Store::new(), &[], &edits)?)?;
    let choices = sources.map(|a| first(a) as Id + 1);
    let offers: Vec<_> = (1..=n as Id).collect();
    for (k, sub) in choices.into_iter().enumerate() {
        let id = 2000 + 2 * k as Id;
        p = event(
            f,
            &mut s,
            p,
            id,
            D::Acquire {
                subject: sub,
                parents: vec![],
                offers: offers.clone(),
                evidence: inputs.clone(),
                complete: true,
                reason: "supplied response table surviving the seeds".into(),
            },
        )?;
        p = event(
            f,
            &mut s,
            p,
            id + 1,
            qualify(
                id,
                inputs.clone(),
                false,
                true,
                "seed agreement allows investigation only",
            ),
        )?;
    }
    let mut edges = vec![];
    for (k, target) in choices.into_iter().enumerate() {
        let id = 8000 + k as Id;
        edges.push(EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.,
            body: Body::new("select", id, &[])?,
        });
    }
    let c = commit(
        &s,
        &[p],
        &[put(900, "gate", &[])?, Edit::SetRow(900, edges)],
    )?;
    p = publish(f, &mut s, c)?;
    p = event(
        f,
        &mut s,
        p,
        2100,
        D::Acquire {
            subject: 900,
            evidence: training,
            parents: vec![2001, 2003],
            offers,
            complete: true,
            reason: "no single table fits, first compatible table per context".into(),
        },
    )?;
    // Only now introduce check outcomes.
    let mut eval = vec![];
    let mut evidence = vec![];
    let mut passed = true;
    let graph = Graph::open(&s, p)?;
    for (k, t) in sources.into_iter().enumerate() {
        for &q in check {
            let y = rows[t][q];
            let v = execute(&graph, k, q)?;
            passed &= v == y;
            let id = 1000 + k as Id * 100 + q as Id;
            eval.push(put(
                id,
                "assessment",
                &[
                    ("port", Value::Uint(k as Id)),
                    ("probe", Value::Uint(q as Id)),
                    ("outcome", Value::Int(y)),
                    ("observed", Value::Int(v)),
                ],
            )?);
            evidence.push(proof(q, id));
        }
    }
    let c = commit(&s, &[p], &eval)?;
    p = publish(f, &mut s, c)?;
    event(
        f,
        &mut s,
        p,
        2101,
        qualify(
            2100,
            evidence,
            passed,
            false,
            if passed {
                "all held probes correct"
            } else {
                "held disagreement"
            },
        ),
    )?;
    println!(
        "{}",
        json!({"pairs":n*n,"extended":extended,"positions":n*n*2*check.len(),"single":pooled,"two_context":exact,"reversed":shifted,"sample":sources,"chosen":choices,"sample_execute":passed})
    );
    Ok(())
}
fn execute(g: &Graph, k: usize, q: usize) -> R<i64> {
    let target = g.row(900)?.uses()[k].target;
    match g.get(target)?.record.get(&format!("v{q}")) {
        Some(Value::Int(v)) => Ok(v),
        _ => Err("missing value".into()),
    }
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    if a[1] == "fit" {
        return fit(
            &mut Repository::create(path, Durability::Device)?,
            serde_json::from_reader(io::stdin())?,
        );
    }
    let mut f = Repository::open(path, Durability::Device)?;
    let mut s = f.load(Verify::Now)?;
    let p = f.head("audit")?.ok_or("missing head")?;
    let h = History::open(&s, p)?;
    assert_eq!(h.independence(2101)?, Independence::DeclaredDisjoint);
    assert!(matches!(h.independence(2001)?, Independence::Overlap(_)));
    let g = Graph::open(&s, p)?;
    let mut n = 0;
    for v in g.nodes()?.iter().filter(|v| v.record.label == "assessment") {
        let index = |k| match v.record.get(k) {
            Some(Value::Uint(x)) => x as usize,
            _ => panic!("missing index"),
        };
        let y = execute(&g, index("port"), index("probe"))?;
        assert_eq!(v.record.get("observed"), Some(Value::Int(y)));
        n += 1;
    }
    let active = h.standing(2100, "public_table").is_some();
    if a[1] == "cut" {
        assert!(active);
        let c = commit(
            &s,
            &[p],
            &[put(
                9900,
                "finding",
                &[("kind", Value::Text("controlled withdrawal"))],
            )?],
        )?;
        let q = publish(&mut f, &mut s, c)?;
        event(
            &mut f,
            &mut s,
            q,
            2200,
            D::Revoke {
                target: 2001,
                finding: 9900,
                reason: "conditional source suspended".into(),
            },
        )?;
    } else {
        assert_eq!(a[1], "check");
    }
    assert!(h.standing(2002, "public_table").unwrap().promote);
    println!(
        "{}",
        json!({"before_action_active":active,"measurements_replayed":n,"independent":"DeclaredDisjoint","seed":"Overlap","sibling":true})
    );
    Ok(())
}
