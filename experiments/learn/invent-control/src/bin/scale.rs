//! Native shape control. Stable identities across batch boundaries.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::json;
use std::{path::Path, time::Instant};
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    let n: usize = a[3].parse()?;
    let batch: usize = a[4].parse()?;
    let pairs = n * 63771 / 100000;
    let total = n + 2 * pairs + 4;
    let uses = n * 418858 / 100000;
    let start = Instant::now();
    let ms = || start.elapsed().as_secs_f64() * 1000.;
    if a[1] == "fit" {
        let mut repo = Repository::create(path, Durability::Device)?;
        let mut s = Store::new();
        let mut parents = vec![];
        let mut work = [0.; 4];
        for begin in (0..total).step_by(batch) {
            let t = ms();
            let mut e = vec![];
            for i in begin..total.min(begin + batch) {
                let id = (i + 1) as Id;
                if i < n {
                    let text = format!(
                        "Synthetic occurrence {} in a short independent record.",
                        i % 113
                    );
                    e.push(Edit::PutNode(
                        id,
                        Body::new("Story", id, &[("text", Value::Text(&text))])?,
                    ));
                } else {
                    e.push(attrs(
                        id,
                        if i >= n + 2 * pairs {
                            "Root"
                        } else if (i - n).is_multiple_of(2) {
                            "Span"
                        } else {
                            "Evidence"
                        },
                        &[("code", i as i64)],
                    )?);
                    let count = uses / (total - n) + usize::from(i - n < uses % (total - n));
                    let refs = (0..count)
                        .map(|j| {
                            (
                                if j == 0 {
                                    id - 1
                                } else {
                                    ((i * 73 + j * 17) % n + 1) as Id
                                },
                                "Source",
                            )
                        })
                        .collect::<Vec<_>>();
                    e.push(row(id, &refs)?);
                }
            }
            let t1 = ms();
            let c = commit(&s, &parents, &e)?;
            drop(e);
            let t2 = ms();
            repo.publish("native", &c, &[])?;
            let t3 = ms();
            parents = vec![c.admit(&mut s)?];
            let t4 = ms();
            for (v, d) in work.iter_mut().zip([t1 - t, t2 - t1, t3 - t2, t4 - t3]) {
                *v += d;
            }
        }
        println!(
            "{}",
            json!({"nodes":total,"uses":uses,"ms":ms(),"build_commit_publish_admit":work,"pin":hex(parents[0])})
        );
    } else {
        let repo = Repository::open(path, Durability::Device)?;
        let h = repo.head("native")?.ok_or("head")?;
        let t1 = ms();
        let s = repo.load(Verify::Now)?;
        let t2 = ms();
        let g = Graph::open(&s, h)?;
        let state = g.state();
        let t3 = ms();
        let mut edges = 0;
        for i in 1..=total {
            let id = i as Id;
            std::hint::black_box(g.get(id)?);
            edges += g.row(id)?.uses().len();
        }
        assert_eq!(edges, uses);
        let t4 = ms();
        let id = total as Id;
        let mut scratch = s;
        let c =
            commit(&scratch, &[h], &[attrs(id, "Root", &[("code", -1)])?])?.admit(&mut scratch)?;
        assert_ne!(Graph::open(&scratch, c)?.state(), state);
        let back = commit(
            &scratch,
            &[c],
            &[attrs(id, "Root", &[("code", total as i64 - 1)])?],
        )?
        .admit(&mut scratch)?;
        assert_eq!(Graph::open(&scratch, back)?.state(), state);
        println!(
            "{}",
            json!({"state":hex(state),"repo_load_graph_scan_restore":[t1,t2-t1,t3-t2,t4-t3,ms()-t4]})
        );
    }
    Ok(())
}
