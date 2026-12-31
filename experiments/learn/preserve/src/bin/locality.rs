//! Same pinned native base, varying run length and submission order independently.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use std::{path::Path, time::Instant};
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let repo = Repository::open(Path::new(&a[1]), Durability::Device)?;
    let p = repo.head("native")?.ok_or("branch")?;
    assert_eq!(hex(p), a[2]);
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, p)?;
    const N: usize = 4526;
    let mut out = vec![];
    for groups in [1usize, 4, 16, 64, 256, 1024, N] {
        let mut edits = vec![];
        for j in 0..N {
            let group = j * groups / N;
            let start = (group * N).div_ceil(groups);
            let id = (100001 + group * 127542 / groups + j - start) as Id;
            let r = g.get(id)?.record;
            assert_eq!(int(r, "code")?, id as i64 - 1);
            edits.push(attrs(id, r.label, &[("code", -(id as i64))])?);
        }
        let mut expected = None;
        let mut pins = [None, None];
        for trial in 0..6 {
            let t = Instant::now();
            let c = commit(&s, &[p], &edits)?;
            let micros = t.elapsed().as_micros();
            let result = (c.pin(), c.segment().bytes().len());
            assert_eq!(result, *pins[trial % 2].get_or_insert(result));
            let mut scratch = repo.load(Verify::Now)?;
            let h = c.admit(&mut scratch)?;
            let changed = Graph::open(&scratch, h)?;
            let state = changed.state();
            assert_eq!(state, *expected.get_or_insert(state));
            for j in 0..N {
                let group = j * groups / N;
                let id =
                    (100001 + group * 127542 / groups + j - (group * N).div_ceil(groups)) as Id;
                assert_eq!(int(changed.get(id)?.record, "code")?, -(id as i64));
            }

            out.push(serde_json::json!({"state":hex(state),"groups":groups,"reverse":trial%2!=0,"pin":hex(result.0),"segment":result.1,"prepare_us":micros}));
            edits.reverse();
        }
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
