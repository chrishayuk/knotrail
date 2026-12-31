//! Same individual edits either adjacent or distributed through a pinned state.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::json;
use std::{path::Path, time::Instant};
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let file = Path::new(&a[1]);
    let mut repo = Repository::open(file, Durability::Device)?;
    let head = repo.head("native")?.ok_or("branch")?;
    assert_eq!(hex(head), a[2]);
    let t = Instant::now();
    let s = repo.load(Verify::Now)?;
    let load = t.elapsed().as_micros();
    let g = Graph::open(&s, head)?;
    let t = Instant::now();
    let count: usize = a[3].parse()?;
    let mut edits = vec![];
    for j in 0..count {
        let id = (100001
            + if a[4] == "spread" {
                j * 127542 / count
            } else {
                j
            }) as Id;
        let r = g.get(id)?.record;
        assert_eq!(
            int(r, "code")?,
            if a[5] == "edit" {
                id as i64 - 1
            } else {
                -(id as i64)
            }
        );
        let v = if a[5] == "edit" {
            -(id as i64)
        } else {
            id as i64 - 1
        };
        edits.push(attrs(id, r.label, &[("code", v)])?);
    }
    let inspect = t.elapsed().as_micros();
    let t = Instant::now();
    let c = commit(&s, &[head], &edits)?;
    let prep = t.elapsed().as_micros();
    let bytes = c.segment().bytes().len();
    let t = Instant::now();
    let next = repo.publish("native", &c, &[])?;
    let publish = t.elapsed().as_micros();
    println!(
        "{}",
        json!({"prior":hex(g.state()),"pin":hex(next),"load_us":load,"validate_us":inspect,"prepare_us":prep,"publish_us":publish,"segment":bytes})
    );
    Ok(())
}
