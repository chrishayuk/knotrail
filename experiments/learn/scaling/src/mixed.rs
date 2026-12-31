//! A missing old selection flips the independence result. Even and odd
//! children differ only in whether they used an intervening promotion.
use super::*;
const BASE: Id = 100_000;
fn item(i: Id, phase: Id) -> Submission {
    let parent = BASE + i * 5;
    let id = parent + phase;
    let def = 1000 + 2 * i;
    let via_grant = i.is_multiple_of(2);
    let decision = match phase {
        0 | 2 => D::Acquire {
            subject: def + u64::from(phase == 2),
            evidence: vec![Evidence {
                node: 3,
                group: Some("train".into()),
            }],
            parents: if phase == 0 {
                vec![]
            } else {
                vec![parent + u64::from(via_grant)]
            },
            offers: vec![def, def + 1],
            complete: true,
            reason: if phase == 2 && via_grant {
                "promoted by initial assessment"
            } else {
                "direct"
            }
            .into(),
        },
        1 | 3 | 4 => D::Qualify {
            acquisition: if phase == 4 { parent + 2 } else { parent },
            scope: "evaluation".into(),
            evidence: if phase == 3 {
                vec![Evidence {
                    node: 5,
                    group: Some("other".into()),
                }]
            } else {
                obs()
            },
            complete: true,
            permissions: Permissions {
                execute: phase == 3 || (phase == 4 && !via_grant),
                promote: phase == 1,
            },
            reason: "policy control".into(),
        },
        _ => unreachable!(),
    };
    Submission {
        id,
        first_edge: 16 * id,
        decision,
        investigation: Some(Investigation {
            family: 4,
            candidates: 4096,
            round: Some(i + 1),
        }),
        evidence_from: matches!(phase, 1 | 4).then_some(101),
    }
}
pub fn build(n: Id, path: &str) -> R<()> {
    let start = Instant::now();
    let mut s = Store::new();
    let families = n / 5;
    let mut edits = vec![node(3, "train")?, node(4, "family")?, node(5, "other")?];
    for i in 10..18 {
        edits.push(node(i, "case")?)
    }
    for i in 0..families * 2 {
        edits.push(node(1000 + i, "definition")?);
    }
    let p = commit(&s, &[], &edits)?.admit(&mut s)?;
    let mut h = History::open(&s, p)?;
    let p = h.panel(&s, 101, 200, &obs())?.admit(&mut s)?;
    h.advance(&s, p)?;
    for b in (0..families).step_by(100) {
        for phase in 0..5 {
            let offers = (b..(b + 100).min(families))
                .map(|i| item(i, phase))
                .collect::<Vec<_>>();
            let p = h.append_batch(&s, &offers)?.admit(&mut s)?;
            h.advance(&s, p)?;
        }
    }
    let build = start.elapsed().as_micros();
    let head = h.head();
    let mut file = File::create_new(path)?;
    let seal = compact_to(&s, &[head], usize::MAX, &mut file)?;
    println!(
        "{}",
        json!({"head":hex(head),"seal":hex(seal),"decisions":n,"build_us":build,"pack_bytes":file.metadata()?.len()})
    );
    Ok(())
}
pub fn cold(path: &str, seal: Pin, head: Pin, n: Id) -> R<()> {
    let mut s = Store::new();
    s.attach(std::fs::read(path)?, seal, Verify::Now)?;
    let t = Instant::now();
    let mut h = History::open(&s, head)?;
    let open = t.elapsed().as_micros();
    let t = Instant::now();
    let v = h.current();
    let project = t.elapsed().as_micros();
    let families = n / 5;
    let mut overlap = 0;
    for i in 0..families {
        let parent = BASE + i * 5;
        let child = parent + 2;
        let expected = i.is_multiple_of(2);
        let check = v.independence(child + 2)?;
        assert_eq!(check, h.independence(child + 2)?);
        match check {
            Independence::Overlap(g) => {
                assert!(expected);
                assert_eq!(g.len(), 8);
                overlap += 1;
            }
            Independence::DeclaredDisjoint => assert!(!expected),
            _ => panic!("missing evidence"),
        }
        assert!(!v.standing(parent, "evaluation").unwrap().promote);
        assert_eq!(v.standing(child, "evaluation").unwrap().execute, !expected);
        for phase in 0..5 {
            let expected = item(i, phase);
            let saved = h.get(parent + phase).unwrap();
            assert_eq!(saved.decision, expected.decision);
            assert_eq!(saved.investigation, expected.investigation);
            assert_eq!(saved.evidence_from, expected.evidence_from);
        }
    }
    assert_eq!(v.entries().count() as Id, n - families / 2);
    // Selectively retrieve a superseded assessment absent from the projection.
    let historic = BASE + 6;
    assert!(!v.entries().any(|e| e.id == historic));
    let p = h.get(historic).unwrap().revision;
    assert_eq!(
        History::inspect(&Graph::open(&s, p)?, historic)?,
        item(1, 1)
    );
    // A finding about the old decision invalidates the exposed child only.
    let revoke = D::Revoke {
        target: BASE + 1,
        finding: 5,
        reason: "old selection overturned".into(),
    };
    let q = h.append(&s, 900000, 9900000, &revoke)?.admit(&mut s)?;
    h.advance(&s, q)?;
    assert!(h.standing(BASE + 2, "evaluation").is_none());
    assert!(h.standing(BASE, "evaluation").unwrap().execute);
    assert!(h.standing(BASE + 7, "evaluation").unwrap().execute);
    println!(
        "{}",
        json!({"validated_open_us":open,"projection_us":project,"retained":v.entries().count(),"overlap":overlap,"disjoint":families-overlap,"continued":hex(q)})
    );
    Ok(())
}
