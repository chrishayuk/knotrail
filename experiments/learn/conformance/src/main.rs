//! Independent consumer of the public publication experiment.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::history::{Decision, Evidence, History, Submission};
use learn_publication::{self as api, Definition, Permissions, Request};
use std::{path::Path, time::Instant};
type R<T> = Result<T, Box<dyn std::error::Error>>;
const BRANCH: &str = "client/evidence";
const ACQ: Id = 24_000_000;
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
fn application(kind: &str) -> (&'static str, Id, Id) {
    match kind {
        "game" => ("legal_mask", 1, 2),
        "lexical" => ("suffix", 1, 2),
        "maths" => ("definition", 3, 1_030_000),
        _ => panic!("invalid fixture"),
    }
}
fn create(path: &Path, kind: &str, n: Id, width: Id) -> R<()> {
    let (label, node, evidence) = application(kind);
    let (mut r, p) = if kind == "maths" {
        let mut r = Repository::open(path, Durability::Device)?;
        let p = r.head("invent")?.ok_or("missing teacher")?;
        let s = r.load(Verify::Now)?;
        r.branch_at(BRANCH, p, &s)?;
        (r, p)
    } else {
        let mut r = Repository::create(path, Durability::Device)?;
        let c = commit(
            &Store::new(),
            &[],
            &[
                Edit::PutNode(
                    1,
                    Body::new(
                        label,
                        1,
                        &[("mask", Value::Uint(5)), ("span", Value::Text("un"))],
                    )?,
                ),
                Edit::PutNode(2, Body::new("example", 2, &[])?),
            ],
        )?;
        let p = r.publish(BRANCH, &c, &[])?;
        (r, p)
    };
    let mut s = r.load(Verify::Now)?;
    let mut h = History::open(&s, p)?;
    let obs = vec![Evidence {
        node: evidence,
        group: Some("observed".to_owned()),
    }];
    let c = h.append(
        &s,
        ACQ,
        ACQ * 8,
        &Decision::Acquire {
            subject: node,
            evidence: obs.clone(),
            parents: vec![],
            offers: vec![],
            complete: false,
            reason: "fixture with incomplete provenance".into(),
        },
    )?;
    let q = c.clone().admit(&mut s)?;
    h.advance(&s, q)?;
    r.publish(BRANCH, &c, &[])?;
    let start = Instant::now();
    for offset in (0..n).step_by(width as usize) {
        let mut entries = vec![];
        for i in offset..(offset + width).min(n) {
            let id = ACQ + i + 1;
            let role = if i % width == 0 {
                kind.to_owned()
            } else {
                format!("shadow-{}", i % width)
            };
            let decision = Decision::Qualify {
                acquisition: ACQ,
                scope: api::scope(&role, "fixture-v1"),
                permissions: Permissions {
                    execute: true,
                    promote: false,
                },
                reason: "diagnostic replay on the same evidence".into(),
                evidence: obs.clone(),
                complete: false,
            };
            entries.push(Submission {
                id,
                first_edge: id * 8,
                decision,
                investigation: None,
                evidence_from: None,
            });
        }
        let c = h.append_batch(&s, &entries)?;
        let q = c.clone().admit(&mut s)?;
        h.advance(&s, q)?;
        r.publish(BRANCH, &c, &[])?;
    }
    let req = Request {
        executable: Definition { revision: p, node },
        authority: h.head(),
        acquisition: ACQ,
        qualification: ACQ + 1 + (n - 1) / width * width,
        scope: kind.into(),
        version: "fixture-v1".into(),
    };
    let prepare = start.elapsed().as_micros();
    drop(h);
    drop(s);
    let start = Instant::now();
    let live = api::publish(&mut r, None, &req)?;
    let elapsed = start.elapsed().as_micros();
    drop(r);
    println!(
        "create {n} {width} {prepare} {elapsed} {} {} {}",
        std::fs::metadata(path)?.len(),
        hex(live.head),
        hex(p)
    );
    Ok(())
}
fn read(path: &Path, kind: &str, reps: usize) -> R<()> {
    let (label, root, _) = application(kind);
    let r = Repository::open(path, Durability::Device)?;
    let at = api::head(&r)?.ok_or("unpublished")?;
    let start = Instant::now();
    let snap = api::historical(&r, at)?;
    let cold = start.elapsed().as_micros();
    let req = &snap.request;
    assert_eq!(req.scope, kind);
    assert_eq!(req.version, "fixture-v1");
    let mut times = vec![];
    let invoke = |g: &Graph<'_>, id: Id| {
        assert_eq!(id, root);
        assert_eq!(g.commit(), req.executable.revision);
        let n = g.get(id).unwrap();
        assert_eq!(n.record.label, label);
        if kind == "maths" {
            assert_eq!(r.head("invent").unwrap(), Some(g.commit()));
            let mut child = std::process::Command::new(std::env::var("INVENT").unwrap())
                .arg(path)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            use std::io::Write;
            writeln!(
                child.stdin.take().unwrap(),
                r#"{{"op":"predict","pin":"{}","id":{},"inputs":[[4,4],[4,5]]}}"#,
                hex(g.commit()),
                id
            )
            .unwrap();
            let result = child.wait_with_output().unwrap();
            assert!(result.status.success());
            let out = String::from_utf8(result.stdout).unwrap();
            assert!(
                out.contains("\"answers\":[[0,50],[1,") && out.contains(&hex(g.commit())),
                "{out}"
            );
        } else if kind == "game" {
            let Some(Value::Uint(mask)) = n.record.get("mask") else {
                panic!()
            };
            assert_eq!(0b110 & mask, 4);
        } else {
            let Some(Value::Text(k)) = n.record.get("span") else {
                panic!()
            };
            assert!("sun".ends_with(k));
        }
        id
    };
    for _ in 0..reps {
        let start = Instant::now();
        let result = api::execute(&r, at, req, invoke)?;
        times.push(start.elapsed().as_micros());
        assert_eq!(result, root);
    }
    times.sort_unstable();
    assert!(api::promote(&r, at, req, |_, _| panic!("promotion")).is_err());
    let started = Instant::now();
    let live = api::Live::open(path)?;
    let session = live.bind(at, req)?;
    let bind = started.elapsed().as_micros();
    let mut hot = vec![];
    for _ in 0..if kind == "maths" { 3 } else { 101 } {
        let t = Instant::now();
        assert_eq!(session.execute(invoke)?, root);
        hot.push(t.elapsed().as_nanos());
    }
    hot.sort_unstable();
    assert!(session.promote(|_, _| panic!("session promotion")).is_err());
    println!(
        "bind_us_hot_ns {bind} {} {} {}",
        hot[0],
        hot[hot.len() / 2],
        hot[hot.len() - 1]
    );
    let mut other = req.clone();
    other.version = "fixture-v2".into();
    assert!(api::execute(&r, at, &other, |_, _| panic!("version drift")).is_err());
    println!(
        "read {cold} {} {} {}",
        times[0],
        times[reps / 2],
        times[reps - 1]
    );
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    match &*a[1] {
        "create" => create(path, &a[3], a[4].parse()?, a[5].parse()?),
        "read" => read(path, &a[3], a[4].parse()?),
        _ => Err("unknown operation".into()),
    }
}
