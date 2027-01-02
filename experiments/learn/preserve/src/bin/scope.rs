//! A diagnostic history, separate from the live publication protocol.
use knotrail::ordered2::*;
use learn_invent_control::*;
use serde::Deserialize;
use std::path::Path;
const NAME: &str = "review/example";
#[derive(Deserialize)]
struct Condition {
    q: Policy,
    clock: i64,
    original: Finding,
    withdraw: Finding,
    sham: Finding,
}
#[derive(Deserialize, PartialEq)]
struct Finding {
    renamed: i64,
    change: [f64; 2],
}
#[derive(Deserialize)]
struct Audit {
    condition: Condition,
}
fn write(path: &Path) -> R<()> {
    let audit: Audit = serde_json::from_reader(std::io::stdin())?;
    let c = audit.condition;
    assert!(c.original == c.sham && c.original.renamed == 25 && c.original.change == [0., 0.]);
    assert!(c.withdraw.renamed == 0 && c.withdraw.change.iter().all(|&v| v < 0.));
    let mut repo = Repository::open(path, Durability::Device)?;
    let mut s = repo.load(Verify::Now)?;
    let mut p = repo.head("preserve")?.ok_or("model")?;
    repo.branch_at(NAME, p, &s)?;
    for stage in 0..4 {
        let mut edits = vec![];
        if stage == 0 {
            edits.extend(graph(c.q, [2010, 2011, 2012, 2013, 2014, 2015, 2016])?);
            edits.push(attrs(
                2020,
                "OriginalSupport",
                &[
                    ("onset_min", 12),
                    ("onset_max", 36),
                    ("success", 193),
                    ("denominator", 200),
                    ("independent", 1),
                    ("ticks", 64),
                    ("audits", 3),
                ],
            )?);
            edits.push(attrs(
                2021,
                "QualifiedPopulationTie",
                &[("matching_onsets", c.original.renamed)],
            )?);
            edits.push(row(
                2021,
                &[(2010, "Candidate"), (2020, "Requires"), (2, "ProposedBy")],
            )?);
            edits.push(attrs(2022, "Withheld", &[("execute", 0), ("promote", 0)])?);
        }
        if stage == 2 {
            edits.push(attrs(2023, "DisabledTick", &[("time", c.clock)])?);
            edits.push(row(2023, &[(2020, "Overrides")])?);
            edits.push(attrs(
                2024,
                "DisqualifiedPopulationTie",
                &[("matching_onsets", c.withdraw.renamed)],
            )?);
            edits.push(row(2024, &[(2010, "Candidate"), (2023, "Requires")])?);
        }
        let id = 2100 + stage;
        edits.push(attrs(
            id,
            "Standing",
            &[
                ("current", i64::from(stage == 0)),
                ("superseded", i64::from(stage != 0)),
                ("valid_here", i64::from(stage != 2)),
                ("retained", 1),
            ],
        )?);
        let mut refs = vec![
            (2021, "Finding"),
            (2022, "Permission"),
            (if stage == 2 { 2023 } else { 2020 }, "InScope"),
        ];
        if stage > 0 {
            refs.push((id - 1, "Previous"))
        }
        if stage == 2 {
            refs.push((2024, "Challenge"))
        }
        edits.push(row(id, &refs)?);
        let entry = commit(&s, &[p], &edits)?;
        repo.publish(NAME, &entry, &[])?;
        p = entry.admit(&mut s)?;
    }
    Ok(())
}
fn read_back(path: &Path) -> R<()> {
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let mut p = repo.head(NAME)?.ok_or("scope")?;
    for stage in (0..4).rev() {
        let g = Graph::open(&s, p)?;
        let id = 2100 + stage;
        let v = g.get(id)?.record;
        let f = link(&g, id, "Finding")?;
        let perm = g.get(link(&g, id, "Permission")?)?.record;
        let valid = link(&g, f, "Requires")? == link(&g, id, "InScope")?;
        assert_eq!(valid, stage != 2);
        assert_eq!(int(v, "valid_here")?, i64::from(valid));
        assert_eq!(int(v, "retained")?, 1);
        assert_eq!(int(v, "superseded")?, i64::from(stage > 0));
        assert_eq!(int(v, "current")?, i64::from(stage == 0));
        assert_eq!((int(perm, "execute")?, int(perm, "promote")?), (0, 0));
        if stage > 0 {
            assert_eq!(link(&g, id, "Previous")?, id - 1)
        }
        if !valid {
            assert_eq!(
                link(&g, link(&g, id, "Challenge")?, "Requires")?,
                link(&g, id, "InScope")?
            )
        }
        let (q, _) = read(&g, link(&g, f, "Candidate")?)?;
        println!(
            "{}",
            serde_json::json!({"revision":hex(p),"stage":stage,"finding":g.get(f)?.record.label,"valid_here":valid,"superseded":int(v,"superseded")?,"execute":int(perm,"execute")?,"promote":int(perm,"promote")?,"candidate":q})
        );
        p = g.parents()?[0];
    }
    assert_eq!(p, repo.head("preserve")?.ok_or("source")?);
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    match a[1].as_str() {
        "write" => write(path),
        "cold" => read_back(path),
        _ => Err("operation".into()),
    }
}
