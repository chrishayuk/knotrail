//! Diagnostic history fixture. No publication or authority API.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde::Deserialize;
use std::path::Path;
#[derive(Deserialize)]
struct Case {
    panel: i64,
    edit: i64,
    status: i64,
    policy: Policy,
    delta: i64,
    n: i64,
    effect: i64,
    protected: [i64; 4],
    discordant: [i64; 4],
}
const NAME: &str = "diagnostic";
const STATUS: [&str; 4] = ["Qualified", "Qualified", "Disqualified", "Unresolved"];
fn write(path: &Path) -> R<()> {
    let cases: [Case; 4] = serde_json::from_reader(std::io::stdin())?;
    let mut repo = Repository::create(path, Durability::Device)?;
    let mut s = Store::new();
    let mut edits = vec![attrs(
        1,
        "PairedBounds",
        &[
            ("margin_bp", 200),
            ("alpha_bp", 500),
            ("endpoints", 4),
            ("deployment", 100000),
            ("bill_milli", 554247426),
        ],
    )?];
    for (i, c) in cases.iter().enumerate() {
        assert_eq!(c.status, [1, 1, -1, 0][i]);
        let id = 100 * (i + 1) as Id;
        edits.extend(graph(c.policy, std::array::from_fn(|j| id + j as Id))?);
        edits.push(attrs(
            id + 10,
            "Evidence",
            &[
                ("panel", c.panel),
                ("edit", c.edit),
                ("n", c.n),
                ("delta", c.delta),
                ("effect", c.effect),
            ],
        )?);
        let mut ports = vec![];
        for (j, name) in [
            "FirstRecovery",
            "FirstChild",
            "RecurringRecovery",
            "RecurringChild",
        ]
        .into_iter()
        .enumerate()
        {
            let target = id + 20 + j as Id;
            edits.push(attrs(
                target,
                "PairedCounts",
                &[("delta", c.protected[j]), ("discordant", c.discordant[j])],
            )?);
            ports.push((target, name));
        }
        edits.push(row(id + 10, &ports)?);
        edits.push(attrs(id + 11, STATUS[i], &[])?);
        edits.push(row(
            id + 11,
            &[(id, "Candidate"), (id + 10, "From"), (1, "Under")],
        )?);
        edits.push(attrs(
            id + 12,
            "Standing",
            &[("execute", 0), ("promote", 0), ("retained", 1)],
        )?);
        edits.push(row(id + 12, &[(id + 11, "Finding")])?);
    }
    let mut parents = vec![];
    for batch in [
        edits,
        vec![
            attrs(500, "Provisional", &[])?,
            row(500, &[(411, "Investigate")])?,
            attrs(501, "Superseded", &[])?,
            row(501, &[(111, "Earlier"), (211, "Replacement")])?,
        ],
        vec![
            attrs(502, "EvidenceWithdrawal", &[])?,
            row(502, &[(210, "Withdrawn")])?,
            attrs(503, "Invalidated", &[])?,
            row(503, &[(211, "Finding"), (502, "Reason")])?,
        ],
    ] {
        let c = commit(&s, &parents, &batch)?;
        repo.publish(NAME, &c, &[])?;
        parents = vec![c.admit(&mut s)?];
    }
    Ok(())
}
fn inspect(path: &Path) -> R<()> {
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let mut p = repo.head(NAME)?.ok_or("head")?;
    for stage in (0..3).rev() {
        let g = Graph::open(&s, p)?;
        for (i, label) in STATUS.iter().enumerate() {
            let id = (i + 1) as Id * 100;
            let f = link(&g, id + 12, "Finding")?;
            assert_eq!(g.get(f)?.record.label, *label);
            let (policy, _) = read(&g, link(&g, f, "Candidate")?)?;
            let e = link(&g, f, "From")?;
            assert_eq!(int(g.get(link(&g, f, "Under")?)?.record, "margin_bp")?, 200);
            assert_eq!(int(g.get(e)?.record, "n")?, 2048);
            for k in ["execute", "promote"] {
                assert_eq!(int(g.get(id + 12)?.record, k)?, 0)
            }
            assert_eq!(int(g.get(id + 12)?.record, "retained")?, 1);
            println!(
                "{stage} {} {label} {policy:?} edit {}",
                hex(p),
                int(g.get(e)?.record, "edit")?
            );
        }
        if stage >= 1 {
            assert_eq!(link(&g, 500, "Investigate")?, 411);
            assert_eq!(link(&g, 501, "Earlier")?, 111);
            assert_eq!(link(&g, 501, "Replacement")?, 211);
        } else {
            assert!(g.get(500).is_err() && g.get(501).is_err());
        }
        if stage == 2 {
            assert_eq!(link(&g, 503, "Finding")?, 211);
            assert_eq!(
                link(&g, link(&g, 503, "Reason")?, "Withdrawn")?,
                link(&g, 211, "From")?
            );
        } else {
            assert!(g.get(503).is_err());
        }
        if stage > 0 {
            p = g.parents()?[0]
        }
    }
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    match a[1].as_str() {
        "write" => write(path),
        "cold" => inspect(path),
        _ => Err("mode".into()),
    }
}
