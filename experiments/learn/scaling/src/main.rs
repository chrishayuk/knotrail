//! Deterministic, consumer-free cold tests on native Core segments.
mod mixed;
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::{
    evidence::{Independence, Permissions},
    history::{Decision as D, Evidence, History, Investigation, Submission},
};
use serde_json::json;
use std::{fs::File, hint::black_box, time::Instant};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(pin: Pin) -> String {
    pin.iter().map(|n| format!("{n:02x}")).collect()
}
fn unhex(text: &str) -> Pin {
    assert_eq!(text.len(), 64);
    std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
}
fn node(i: Id, label: &str) -> R<Edit> {
    Ok(Edit::PutNode(
        i,
        Body::new(label, i, &[("value", Value::Uint(i % 7))])?,
    ))
}
fn obs() -> Vec<Evidence> {
    (10..18)
        .map(|node| Evidence {
            node,
            group: Some(format!("origin_{node}")),
        })
        .collect()
}
fn grant(i: Id) -> Permissions {
    Permissions {
        execute: (i / 100 + i).is_multiple_of(2),
        promote: i.is_multiple_of(3),
    }
}
fn row(i: Id, shared: bool) -> Submission {
    let id = 1000 + i;
    Submission {
        id,
        first_edge: id * 16,
        investigation: Some(Investigation {
            family: 4,
            candidates: 1024 + (i % 17),
            round: Some(i / 100 + 1),
        }),
        decision: D::Qualify {
            acquisition: 100,
            scope: format!("view_{}", i % 100),
            evidence: obs(),
            complete: true,
            permissions: grant(i),
            reason: "measured on the frozen assessment panel".into(),
        },
        evidence_from: shared.then_some(101),
    }
}
fn initialise(s: &mut Store) -> R<History> {
    let mut edits = vec![
        node(1, "definition")?,
        node(2, "alternative")?,
        node(3, "train")?,
        node(4, "family")?,
        node(5, "finding")?,
    ];
    for i in 10..18 {
        edits.push(node(i, "case")?)
    }
    let p = commit(s, &[], &edits)?.admit(s)?;
    let mut h = History::open(s, p)?;
    let input = D::Acquire {
        subject: 1,
        evidence: vec![Evidence {
            node: 3,
            group: Some("teaching".into()),
        }],
        parents: vec![],
        offers: vec![1, 2],
        complete: true,
        reason: "retained".into(),
    };
    let p = h.append(s, 100, 100, &input)?.admit(s)?;
    h.advance(s, p)?;
    let p = h.panel(s, 101, 200, &obs())?.admit(s)?;
    h.advance(s, p)?;
    Ok(h)
}
fn build(mode: &str, n: Id, width: Id, path: &str) -> R<()> {
    assert!(matches!(mode, "shared" | "direct" | "prefix"));
    assert!(width > 0 && width <= 100 && n.is_multiple_of(width));
    let mut s = Store::new();
    let mut h = initialise(&mut s)?;
    let start = Instant::now();
    let (mut prepare, mut advance) = (0, 0);
    for b in (0..n).step_by(width as usize) {
        let rows = (b..b + width)
            .map(|i| row(i, mode == "shared"))
            .collect::<Vec<_>>();
        let t = Instant::now();
        let p = h.append_batch(&s, &rows)?.admit(&mut s)?;
        prepare += t.elapsed().as_nanos();
        let t = Instant::now();
        if mode == "prefix" {
            h = History::open(&s, p)?;
        } else {
            h.advance(&s, p)?;
        }
        advance += t.elapsed().as_nanos();
        if b % 10000 == 0 {
            eprintln!("at {} bytes {}", b + width, s.size().1);
        }
    }
    let elapsed = start.elapsed().as_micros();
    let head = h.head();
    let bytes = s.size().1;
    let t = Instant::now();
    let mut file = File::create_new(path)?;
    let seal = compact_to(&s, &[head], usize::MAX, &mut file)?;
    let pack_us = t.elapsed().as_micros();
    let g = Graph::open(&s, head)?;
    println!(
        "{}",
        json!({"mode":mode,"width":width,"decisions":n,"head":hex(head),"seal":hex(seal),"state":hex(g.state()),"counts":g.counts()?,"segment_bytes":bytes,"pack_bytes":file.metadata()?.len(),"pack_us":pack_us,"prepare_us":prepare/1000,"advance_us":advance/1000,"build_us":elapsed})
    );
    Ok(())
}
fn cold(path: &str, seal: Pin, head: Pin, n: Id, shared: bool) -> R<()> {
    let start = Instant::now();
    let mut s = Store::new();
    s.attach(std::fs::read(path)?, seal, Verify::Now)?;
    let load = start.elapsed().as_micros();
    let g = Graph::open(&s, head)?;
    let t = Instant::now();
    let first = History::inspect(&g, 1000)?;
    let first_ns = t.elapsed().as_nanos();
    assert_eq!(first, row(0, shared));
    let t = Instant::now();
    for j in 0..1000 {
        black_box(History::inspect(&g, 1000 + ((j * 9973) % n))?);
    }
    let reads = t.elapsed().as_nanos() / 1000;
    let t = Instant::now();
    let mut h = History::open(&s, head)?;
    let open = t.elapsed().as_micros();
    assert_eq!(h.entries().count(), n as usize + 1);
    for i in 0..n {
        let found = h.get(i + 1000).unwrap();
        let r = row(i, shared);
        assert_eq!(found.decision, r.decision);
        assert_eq!(found.investigation, r.investigation);
        assert_eq!(found.evidence_from, r.evidence_from);
        assert!(found.invalidated.is_none());
    }
    for i in n - 100..n {
        assert_eq!(
            h.standing(100, &format!("view_{}", i % 100)),
            Some(grant(i))
        );
    }
    assert_eq!(h.independence(n + 999)?, Independence::DeclaredDisjoint);
    let t = Instant::now();
    for j in 0..10000 {
        black_box(h.standing(100, &format!("view_{}", j % 100)));
    }
    let standing_ns = t.elapsed().as_nanos() / 10000;
    let t = Instant::now();
    let view = h.current();
    let projection_us = t.elapsed().as_micros();
    let retained = view.entries().count();
    assert_eq!(retained, 101);
    for i in n - 100..n {
        assert_eq!(
            view.standing(100, &format!("view_{}", i % 100)),
            Some(grant(i))
        );
        assert_eq!(view.independence(i + 1000)?, Independence::DeclaredDisjoint);
    }
    // Historical evidence remains readable even after replacing a grant.
    let old = h.get(1000).unwrap().revision;
    assert_eq!(History::inspect(&Graph::open(&s, old)?, 1000)?, first);
    let change = D::Revoke {
        target: 999 + n,
        finding: 5,
        reason: "selective withdrawal".into(),
    };
    let t = Instant::now();
    let next = h.append(&s, 500000, 5000000, &change)?.admit(&mut s)?;
    h.advance(&s, next)?;
    let withdrawal_us = t.elapsed().as_micros();
    assert!(h.standing(100, "view_99").is_none());
    for i in n - 100..n - 1 {
        assert_eq!(
            h.standing(100, &format!("view_{}", i % 100)),
            Some(grant(i))
        );
    }
    let t = Instant::now();
    let p = h.append_batch(&s, &[row(n + 99, shared)])?.admit(&mut s)?;
    h.advance(&s, p)?;
    let restore_us = t.elapsed().as_micros();
    assert_eq!(h.standing(100, "view_99"), Some(grant(n + 99)));
    assert_eq!(h.get(999 + n).unwrap().invalidated, Some(next));
    println!(
        "{}",
        json!({"retained":retained,"projection_us":projection_us,"cold_load_us":load,"validated_open_us":open,"first_ns":first_ns,"select_ns":reads,"standing_ns":standing_ns,"verified":n,"withdrawal_us":withdrawal_us,"new_assessment_us":restore_us,"continued":hex(p)})
    );
    Ok(())
}
fn main() -> R<()> {
    let a = std::env::args().collect::<Vec<_>>();
    match a[1].as_str() {
        "mixed" => mixed::build(a[2].parse()?, &a[3]),
        "verify" => mixed::cold(&a[2], unhex(&a[3]), unhex(&a[4]), a[5].parse()?),
        "build" => build(&a[2], a[3].parse()?, a[4].parse()?, &a[5]),
        "cold" => cold(
            &a[2],
            unhex(&a[3]),
            unhex(&a[4]),
            a[5].parse()?,
            a[6] == "shared",
        ),
        _ => Err("mode".into()),
    }
}
