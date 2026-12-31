//! Alternative grammar. Only rewire existing dependencies.
use super::*;
fn redirect(ids: [Id; 7], site: usize, target: usize) -> R<Edit> {
    if !(1..7).contains(&site) || !(1..7).contains(&target) || (site < 3) != (target < 3) {
        return Err("incompatible depth".into());
    }
    let parent = (site - 1) / 2;
    let mut ports = [
        (ids[2 * parent + 1], "Weak"),
        (ids[2 * parent + 2], "Useful"),
    ];
    ports[(site - 1) % 2].0 = ids[target];
    row(ids[parent], &ports)
}
fn proposals(p: Policy) -> Vec<(usize, usize, Policy)> {
    let mut out = vec![];
    for site in 1..7 {
        for target in 1..7 {
            if site == target || (site < 3) != (target < 3) {
                continue;
            }
            let mut q = p;
            q[site] = p[target];
            if site < 3 {
                for k in [1, 2] {
                    q[2 * site + k] = p[2 * target + k];
                }
            }
            out.push((site, target, q));
        }
    }
    out
}
pub fn search(mut s: Store, mut repo: Repository, pin: knotrail::Pin, f: Fit, signal: J) -> R<J> {
    let p = f.source.policy;
    let ids = f.source.ids;
    let mut work = Work::default();
    let base = Eval::measure(p, &f.train, &mut work);
    let mut trials = vec![];
    let mut invalid = 0;
    for (site, target, q) in proposals(p) {
        if !legal(&q) {
            invalid += 1;
            continue;
        }
        let h = commit(&s, &[pin], &[redirect(ids, site, target)?])?.admit(&mut s)?;
        let (actual, layout) = read_dag(&Graph::open(&s, h)?, ids[0])?;
        assert_eq!(actual, q);
        assert_eq!(layout[site], ids[target]);
        trials.push((site, target, Eval::measure(actual, &f.train, &mut work)));
    }
    let best = trials
        .iter()
        .enumerate()
        .filter(|(_, v)| v.2.preserves(&base) && v.2.net > base.net)
        .min_by_key(|(_, v)| (-v.2.net, v.0, v.1));
    let proposed = best
        .or_else(|| {
            trials
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| (-v.2.net, v.0, v.1))
        })
        .ok_or("no edits")?;
    let (i, &(site, target, ref selected)) = proposed;
    let mut fw = Work::default();
    let fixed = fixed(&f.train, &mut fw);
    let simple = fixed.iter().min_by_key(|v| rank(v, &base)).unwrap();
    let mut review = Work::default();
    let old = Eval::measure(p, &f.check, &mut review);
    let new = Eval::measure(selected.policy, &f.check, &mut review);
    let permit = best.is_some() && new.net > old.net && new.preserves(&old);
    let mut e = vec![];
    record(&mut e, 1000, &base)?;
    record(&mut e, 1001, &old)?;
    record(&mut e, 1002, &new)?;
    let mut refs = vec![
        (ids[0], "Incumbent"),
        (1000, "OriginalFit"),
        (1001, "Before"),
        (1002, "After"),
        (2000 + i as Id, "Proposed"),
        (100, "Apply"),
    ];
    for (j, (_, _, trial)) in trials.iter().enumerate() {
        let id = 2000 + j as Id;
        record(&mut e, id, trial)?;
        refs.push((id, "Considered"));
    }
    e.push(attrs(
        100,
        "Redirect",
        &[("address", site as i64), ("target", target as i64)],
    )?);
    e.push(row(100, &[(ids[site], "Old"), (ids[target], "New")])?);
    e.push(attrs(
        90,
        "Qualification",
        &[
            ("permitted", permit as i64),
            ("positive", signal["positive"].as_i64().unwrap()),
        ],
    )?);
    e.push(row(90, &refs)?);
    let h = persist(&mut repo, &mut s, pin, &e)?;
    Ok(
        json!({"head":hex(h),"base":base,"trials":trials,"invalid":invalid,"work":work,"qualified_fit":best.is_some(),"proposal":[site,target],"check":[old,new],"review":review,"permitted":permit,"simple":simple,"simple_work":fw,"detection":signal}),
    )
}
pub fn replay(path: &Path, h: Hold) -> R<J> {
    let repo = Repository::open(path, Durability::Device)?;
    let pin = repo.head("study")?.ok_or("head")?;
    assert_eq!(hex(pin), h.pin);
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, pin)?;
    let (p, old) = read(&g, link(&g, 90, "Incumbent")?)?;

    let op = link(&g, 90, "Apply")?;
    let r = g.get(op)?.record;
    assert_eq!(r.label, "Redirect");
    let site = int(r, "address")? as usize;
    let target = int(r, "target")? as usize;
    assert_eq!(old[site], link(&g, op, "Old")?);
    assert_eq!(old[target], link(&g, op, "New")?);
    let ids = [777, 110, 219, 5, 65, 417, 32];
    let mut store = Store::new();
    let a = commit(&store, &[], &graph(p, ids)?)?.admit(&mut store)?;
    let b = commit(&store, &[a], &[redirect(ids, site, target)?])?.admit(&mut store)?;
    let c = commit(&store, &[b], &[redirect(ids, site, site)?])?.admit(&mut store)?;
    let (q, shared) = read_dag(&Graph::open(&store, b)?, ids[0])?;
    assert_eq!(shared[site], ids[target]);
    let permitted = verify_decision(&g, p, q)?;
    assert_eq!(
        Graph::open(&store, a)?.state(),
        Graph::open(&store, c)?.state()
    );
    let mut z = json!({"replay":[hex(a),hex(b),hex(c)],"policy":q,"permitted":permitted,"ids":shared,"panels":{}});
    for (k, panel) in h.panels {
        let mut arms = h.controls.clone();
        arms.insert("original".into(), p);
        arms.insert("shadow".into(), q);
        arms.insert("deployed".into(), if permitted { q } else { p });
        for (label, t) in arms {
            z["panels"][&k][label] = compare(&panel.rows, 3, p, t)?;
        }
    }
    Ok(z)
}
