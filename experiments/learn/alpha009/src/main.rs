//! Disposable compatibility probe. Nothing here learns a qualification policy.
use knotrail::{ordered2::*, Pin};
use knotrail_learn::{
    evidence::{Independence, Permissions},
    history::{Decision, Evidence, History},
};
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut r = Repository::open(
        std::path::Path::new(&args.next().unwrap()),
        Durability::Device,
    )?;
    let action = args.next().unwrap();
    let mut s = r.load(Verify::Now)?;
    let producer = r.head("invent")?.unwrap();
    let current = r.head("alpha-audit")?;
    let mut p = current.unwrap_or(producer);
    let mut h = History::open(&s, p)?;
    let scope = "synthetic-check";
    let acq = 20_000_000;
    let evidence = vec![Evidence {
        node: 1_030_000,
        group: Some("same-lesson".into()),
    }];
    let decisions = match action.as_str() {
        "create" if current.is_none() => {
            assert!(h.entries().next().is_none());
            r.branch_at("alpha-audit", producer, &s)?;
            vec![
                Decision::Acquire {
                    subject: 3,
                    parents: vec![],
                    evidence: evidence.clone(),
                    offers: vec![],
                    complete: false,
                    reason: "identified one legacy lesson only".into(),
                },
                Decision::Qualify {
                    acquisition: acq,
                    evidence,
                    complete: false,
                    scope: scope.into(),
                    permissions: Permissions {
                        execute: true,
                        promote: false,
                    },
                    reason: "known overlap, permit replay of training example only".into(),
                },
            ]
        }
        "revoke" if h.entries().count() == 2 => vec![Decision::Revoke {
            target: acq + 1,
            finding: 1_030_000,
            reason: "end of replay".into(),
        }],
        "read" if current.is_some() => vec![],
        _ => return Err("unexpected phase".into()),
    };
    for d in decisions {
        let i = h.entries().count() as u64;
        let c = h.append(&s, acq + i, 40_000_000 + i * 20, &d)?;
        p = c.clone().admit(&mut s)?;
        h.advance(&s, p)?;
        r.publish("alpha-audit", &c, &[])?;
    }
    assert_eq!(r.head("invent")?, Some(producer));
    assert!(matches!(h.independence(acq + 1)?, Independence::Overlap(_)));
    assert!(h.standing(acq, "other").is_none());
    let input = h.get(acq).unwrap().input;
    assert_eq!(producer, input);
    let grant = h.get(acq + 1).unwrap().revision;
    let prior = History::open(&s, grant)?;
    assert!(prior.standing(acq, scope).unwrap().execute);
    let allowed = h.standing(acq, scope).is_some_and(|v| v.execute);
    assert_eq!(allowed, h.entries().count() == 2);
    // Return a route only when the caller's explicit replay permission holds.
    println!(
        "{} {} {}",
        hex(p),
        hex(grant),
        if allowed { hex(input) } else { "deny".into() }
    );
    Ok(())
}
