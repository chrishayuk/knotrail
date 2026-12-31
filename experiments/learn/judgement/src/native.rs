//! Frozen Core programme, contrasting learned versions, and separate external verdict.
use super::*;
use knotrail::{ordered2::*, Id};
fn card(id: Id, c: ResultCard) -> R<Edit> {
    attrs(
        id,
        "Consequence",
        &[
            ("pay", c.pay),
            ("effective", c.effective),
            ("damaged", c.harm),
            ("grants", c.grants),
            ("bill", c.bill),
            ("assessment", c.assessment),
        ],
    )
}
fn recover(g: &Graph, id: Id) -> R<ResultCard> {
    let r = g.get(id)?.record;
    Ok(ResultCard {
        pay: int(r, "pay")?,
        effective: int(r, "effective")?,
        harm: int(r, "damaged")?,
        grants: int(r, "grants")?,
        bill: int(r, "bill")?,
        assessment: int(r, "assessment")?,
    })
}
pub fn write(
    path: &Path,
    options: &[Rule],
    phases: &[Vec<ResultCard>],
    ids: [usize; 2],
    check: [ResultCard; 2],
    approved: bool,
) -> R<[String; 2]> {
    let mut repo = Repository::create(path, Durability::Device)?;
    let mut s = Store::new();
    let mut edits = vec![];
    for (i, r) in options.iter().enumerate() {
        let id = i as Id + 100;
        edits.push(attrs(id, "ReviewPlan", &[])?);
        edits.push(attrs(id + 100, "Screen", &[("band", r.band)])?);
        edits.push(attrs(id + 200, "Retain", &[("width", r.width as i64)])?);
        edits.push(attrs(id + 300, "Purchase", &[("mode", r.buy)])?);
        edits.push(row(
            id,
            &[
                (id + 100, "Screen"),
                (id + 200, "Retain"),
                (id + 300, "Purchase"),
            ],
        )?);
    }
    let mut pins = [String::new(), String::new()];
    let mut parents = vec![];
    for t in 0..2 {
        let mut refs = vec![];
        for (i, &v) in phases[t].iter().enumerate() {
            let id = 1000 + (t * 100 + i) as Id;
            edits.push(card(id, v)?);
            edits.push(row(id, &[(100 + i as Id, "Evaluated")])?);
            refs.push((id, "Trial"));
        }
        let chosen = 100 + ids[t] as Id;
        refs.push((chosen, "Chosen"));
        edits.push(attrs(10 + t as Id, "Fit", &[])?);
        edits.push(row(10 + t as Id, &refs)?);
        if t == 1 {
            edits.push(card(20, check[0])?);
            edits.push(card(21, check[1])?);
            edits.push(attrs(
                30,
                "ExternalReview",
                &[("replace", approved as i64)],
            )?);
            edits.push(row(
                30,
                &[
                    (10, "Before"),
                    (11, "Proposed"),
                    (20, "OldScore"),
                    (21, "NewScore"),
                    (if approved { 11 } else { 10 }, "Active"),
                ],
            )?);
        }
        let c = commit(&s, &parents, &edits)?;
        repo.publish("judgement", &c, &[])?;
        let p = c.admit(&mut s)?;
        pins[t] = hex(p);
        parents = vec![p];
        edits.clear();
    }
    Ok(pins)
}
pub fn read(path: &Path, expected: &str) -> R<(Vec<Rule>, Vec<String>)> {
    let repo = Repository::open(path, Durability::Device)?;
    let pin = repo.head("judgement")?.ok_or("missing")?;
    if hex(pin) != expected {
        return Err("stale".into());
    }
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, pin)?;
    let approve = replace(
        recover(&g, link(&g, 30, "OldScore")?)?,
        recover(&g, link(&g, 30, "NewScore")?)?,
    );
    if int(g.get(30)?.record, "replace")? != i64::from(approve)
        || link(&g, 30, "Active")? != link(&g, 30, if approve { "Proposed" } else { "Before" })?
    {
        return Err("verdict mismatch".into());
    }
    let mut result = vec![];
    let mut labels = vec![];
    for name in ["Before", "Proposed", "Active"] {
        let fit = link(&g, 30, name)?;
        let id = link(&g, fit, "Chosen")?;
        let mut candidates = vec![];
        let mut scores = vec![];
        for u in g.row(fit)?.uses() {
            if u.record.label == "Trial" {
                candidates.push(link(&g, u.target, "Evaluated")?);
                scores.push(recover(&g, u.target)?);
            }
        }
        if candidates[winner(&scores)] != id {
            return Err("selection mismatch".into());
        }
        let field = |role, key| int(g.get(link(&g, id, role)?)?.record, key);
        let rule = Rule {
            band: field("Screen", "band")?,
            width: field("Retain", "width")? as usize,
            buy: field("Purchase", "mode")?,
        };
        if !rules().contains(&rule) {
            return Err("unsupported".into());
        }
        result.push(rule);
        labels.push(name.into());
    }
    Ok((result, labels))
}
