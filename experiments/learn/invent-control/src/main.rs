mod native;
mod search;
mod simulator;
mod structure;
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use native::*;
use search::*;
use serde::Deserialize;
use serde_json::{json, Value as J};
use simulator::{Score, Tape};
use std::{collections::BTreeMap, io, path::Path};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    policy: Policy,
    pin: String,
    ids: [Id; 7],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fit {
    source: Source,
    arrival: Vec<Tape>,
    external: Vec<usize>,
    train: Banks,
    check: Banks,
}
fn fit(path: &Path, f: Fit, mode: &str) -> R<J> {
    let ids = f.source.ids;
    let mut e = graph(f.source.policy, ids)?;
    e.push(Edit::PutNode(
        1,
        Body::new("Origin", 1, &[("pin", Value::Text(&f.source.pin))])?,
    ));
    e.push(row(1, &[(ids[0], "Adaptive")])?);
    let mut s = Store::new();
    let c = commit(&s, &[], &e)?;
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish("study", &c, &[])?;
    let pin = c.admit(&mut s)?;
    let (p, _) = read(&Graph::open(&s, pin)?, ids[0])?;
    let (open, signal) = detect(&f.arrival, p, &f.external, mode);
    let mut result = json!({"entry":hex(pin),"detection":signal});
    if !open {
        return Ok(result);
    }
    if mode == "structure" {
        return structure::search(s, repo, pin, f, signal);
    }
    let mut work = Work::default();
    let base = Eval::measure(p, &f.train, &mut work);
    let (pool, invalid) = trials(&mut s, pin, ids, p, &f.train, &mut work)?;
    let mut fixed_work = Work::default();
    let simple = fixed(&f.train, &mut fixed_work);
    let best = |rows: &[Eval], safe: bool| {
        rows.iter()
            .enumerate()
            .filter(|(_, v)| !safe || v.preserves(&base))
            .min_by_key(|(_, v)| rank(v, &base))
            .map(|(i, _)| i)
    };
    let selected = best(&pool, true).ok_or("no preserving proposal")?;
    let candidate = &pool[selected];
    let mut review = Work::default();
    let old = Eval::measure(p, &f.check, &mut review);
    let new = Eval::measure(candidate.policy, &f.check, &mut review);
    let granted = candidate.net > base.net && new.net > old.net && new.preserves(&old);
    let edits = receipt(
        Decision {
            base: &base,
            trials: &pool,
            selected,
            check: &new,
            before: &old,
            granted,
            evidence: &signal,
        },
        ids,
    )?;
    let head = persist(&mut repo, &mut s, pin, &edits)?;
    result["search"] = json!({"original":base,"invalid":invalid,"legal":pool.len(),"preserving":pool.iter().filter(|x|x.preserves(&base)).count(),"selected":candidate,"unrestricted":pool[best(&pool,false).unwrap()],"work":work,"best_single":pool.iter().filter(|x|distance(p,x.policy)==1).min_by_key(|x|rank(x,&base))});
    result["fixed"] = json!({"free":simple[best(&simple,false).unwrap()],"protected":best(&simple,true).map(|i|&simple[i]),"work":fixed_work});
    result["qualification"] = json!({"before":old,"after":new,"work":review,"granted":granted});
    result["head"] = json!(hex(head));
    Ok(result)
}
#[derive(Deserialize)]
struct Panel {
    budget: usize,
    rows: Vec<Tape>,
}
#[derive(Deserialize)]
struct Hold {
    pin: String,
    panels: BTreeMap<String, Panel>,
    controls: BTreeMap<String, Policy>,
}
fn compare(rows: &[Tape], b: usize, p: Policy, q: Policy) -> R<J> {
    let mut m = Score::default();
    let mut scores = [(vec![], vec![]), (vec![], vec![]), (vec![], vec![])];
    for (j, row) in rows.iter().enumerate() {
        let x = row.play(p, b, j % 2 == 0).score;
        let y = row.play(q, b, j % 2 == 0).score;
        m.add(y);
        for ((a, c), (v, w)) in scores.iter_mut().zip([
            (x.net, y.net),
            (x.recovered, y.recovered),
            (x.acquired, y.acquired),
        ]) {
            a.push((j.to_string(), Some(v as f64)));
            c.push((j.to_string(), Some(w as f64)));
        }
    }
    let mut out = json!({"total":m});
    for ((a, c), name) in scores.into_iter().zip(["net", "recoveries", "children"]) {
        let v = knotrail_learn::qualify_scores(&a, &c)?;
        out[name] = json!([v.improved, v.degraded, v.equal, v.gross_gain, v.gross_loss]);
    }
    Ok(out)
}
fn evaluate(path: &Path, h: Hold) -> R<J> {
    let repo = Repository::open(path, Durability::Device)?;
    let head = repo.head("study")?.ok_or("head")?;
    if hex(head) != h.pin {
        return Err("unexpected revision".into());
    }
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, head)?;
    let (p, q, grant, proof) = reapply(&g)?;
    let ops = program(&g)?;
    let mut result = json!({"replay":proof,"panels":{}});
    for (key, panel) in h.panels {
        let mut controls = h.controls.clone();
        controls.insert("original".into(), p);
        let applied = apply(p, &ops, panel.budget, None);
        controls.insert(
            "deployed".into(),
            if grant { applied.unwrap_or(p) } else { p },
        );
        controls.insert("proposal".into(), applied.unwrap_or(p));
        if panel.budget == 3 {
            assert_eq!(applied, Some(q));
        }
        for i in 0..ops.len() {
            if let Some(r) = apply(p, &ops, panel.budget, Some(i)) {
                controls.insert(format!("cut{i}"), r);
            }
        }
        let mut z = json!({"applicable":applied.is_some()});
        for (name, r) in controls {
            assert!(legal(&r));
            z[name] = compare(&panel.rows, panel.budget, p, r)?
        }
        result["panels"][key] = z;
    }
    Ok(result)
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    let r = match a[1].as_str() {
        "evaluate" => evaluate(path, serde_json::from_reader(io::stdin())?)?,
        "structural-test" => structure::replay(path, serde_json::from_reader(io::stdin())?)?,
        mode @ ("structure" | "none" | "spot" | "auto") => {
            fit(path, serde_json::from_reader(io::stdin())?, mode)?
        }
        _ => return Err("unknown mode".into()),
    };
    println!("{r}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Policy {
        serde_json::from_str::<Source>(include_str!("../original.json"))
            .unwrap()
            .policy
    }
    fn tape(bits: Vec<u8>) -> Tape {
        serde_json::from_value(json!(bits)).unwrap()
    }
    #[test]
    fn unseen_and_observed_zero_are_distinct() {
        let a = tape(vec![0; 64]).play(p(), 3, false);
        let other = tape(a.seen.iter().map(|v| u8::from(!v)).collect()).play(p(), 3, false);
        assert_eq!(a.score, other.score);
        assert_eq!(a.seen, other.seen);
        assert_eq!(a.seen.iter().filter(|&&b| b).count(), 3);
        assert_eq!(a.score.net, -3);
    }
    #[test]
    fn probe_is_not_a_lesson() {
        let m = tape(p().iter().fold(vec![0; 64], |mut v, &t| {
            v[t] = 1;
            v
        }))
        .play(p(), 3, true);
        assert_eq!(m.score.lessons, 0);
        assert_eq!(m.score.acquired, 0);
    }
    #[test]
    fn legal_search_complete() {
        let (mut ps, bad) = candidates(p());
        ps.sort();
        ps.dedup();
        assert_eq!(ps.len() + bad, 7 * 15 + 21 * 225);
        assert!(ps
            .iter()
            .all(|x| legal(x) && (1..=2).contains(&distance(p(), *x))));
    }
    #[test]
    fn mismatch_is_not_reinterpreted() {
        let t = p();
        assert!(apply(t, &[(3, t[3], t[6])], 2, None).is_none());
        assert!(apply(t, &[(3, t[3] + 4, t[6])], 3, None).is_none());
        assert!(apply(t, &[(3, t[3], t[1])], 3, None).is_none());
    }
    #[test]
    fn audit_price_and_child_are_separate() {
        for b in 2..=4 {
            let m = tape(vec![1; 64]).play(p(), b, true).score;
            assert_eq!(m.verified, 2);
            assert_eq!(m.net, m.uses * 4 - b as i64);
            assert_eq!(m.uses, 64 - p()[0] as i64 - b as i64);
        }
    }
}
