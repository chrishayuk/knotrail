//! Explicit finite grammar. Search consumes labels only on observed points.
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;
fn binary(op: &str, l: &Term, r: &Term, lib: &[Entry]) -> Term {
    if let Some(k) = op.strip_prefix('f') {
        return node(
            "apply",
            vec![
                l.clone(),
                r.clone(),
                lib[k.parse::<usize>().unwrap()].term.clone(),
            ],
        );
    }
    node(op, vec![l.clone(), r.clone()])
}
#[derive(Default)]
struct Search {
    tried: u64,
    checks: u64,
    visits: u64,
    matched: u64,
    partial: u64,
    first: Option<Term>,
    groups: BTreeMap<Vec<i64>, u64>,
}
impl Search {
    fn try_term(&mut self, t: &Term, lessons: &[[i64; 3]], pool: &[[i64; 2]]) {
        self.tried += 1;
        for &[x, y, z] in lessons {
            self.checks += 1;
            let (v, n) = execute(t, x, y);
            self.visits += n as u64;
            if v != Some(z) {
                return;
            }
        }
        self.matched += 1;
        let mut values = vec![];
        for &[x, y] in pool {
            let (v, n) = execute(t, x, y);
            self.visits += n as u64;
            let Some(v) = v else {
                self.partial += 1;
                return;
            };
            values.push(v);
        }
        if self.first.is_none() {
            self.first = Some(t.clone())
        }
        *self.groups.entry(values).or_default() += 1;
    }
}
pub fn discover(
    lib: &[Entry],
    lessons: &[[i64; 3]],
    pool: &[[i64; 2]],
    loops: bool,
    guard: bool,
    depth: usize,
    small: bool,
) -> Result<(Option<Term>, J)> {
    if lessons.is_empty() || lessons.len() > 512 || pool.is_empty() || pool.len() > 512 || depth > 3
    {
        return Err("invalid search bounds".into());
    }
    let mut ops = vec!["add".to_string(), "sub".to_string(), "eq".to_string()];
    for (i, e) in lib.iter().enumerate() {
        if e.promoted {
            ops.push(format!("f{i}"));
        }
    }
    if ops.len() > 6 {
        return Err("at most three promoted definitions".into());
    }
    let mut s = Search::default();
    let mut atoms = vec![leaf("x"), leaf("y"), leaf("n0"), leaf("n1")];
    if !small {
        atoms.extend([leaf("n2"), leaf("n3")]);
    }
    for a in &atoms {
        s.try_term(a, lessons, pool)
    }
    let mut levels = vec![atoms.clone()];
    for size in 1..=depth {
        let mut next = vec![];
        for left in 0..size {
            for l in &levels[left] {
                for r in &levels[size - 1 - left] {
                    for op in &ops {
                        let t = binary(op, l, r, lib);
                        s.try_term(&t, lessons, pool);
                        if size < depth {
                            next.push(t);
                        }
                    }
                }
            }
        }
        levels.push(next);
    }
    let straight = s.tried;
    for l in &atoms {
        for r in &atoms {
            let test = binary("eq", l, r, lib);
            for a in &atoms {
                for b in &atoms {
                    let t = node("if", vec![test.clone(), a.clone(), b.clone()]);
                    s.try_term(&t, lessons, pool);
                }
            }
        }
    }
    let before = s.tried;
    if loops {
        let mut vars = vec![leaf("acc"), leaf("i")];
        vars.extend(atoms.clone());
        for count in &atoms {
            for seed in &atoms {
                for a in &vars {
                    for b in &vars {
                        for op in &ops {
                            let step = binary(op, a, b, lib);
                            let rep =
                                |body| node("repeat", vec![count.clone(), seed.clone(), body]);
                            s.try_term(&rep(step.clone()), lessons, pool);
                            if guard {
                                let first = binary("eq", &vars[1], &atoms[2], lib);
                                for alt in &atoms {
                                    let body =
                                        node("if", vec![first.clone(), alt.clone(), step.clone()]);
                                    s.try_term(&rep(body), lessons, pool);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut next = None;
    let mut best = 0;
    let mut distinguishing = vec![];
    for (q, point) in pool.iter().enumerate() {
        let mut hist = BTreeMap::new();
        for values in s.groups.keys() {
            *hist.entry(values[q]).or_insert(0u64) += 1;
        }
        let pairs =
            ((s.groups.len() as u64).pow(2) - hist.values().map(|n| n * n).sum::<u64>()) / 2;
        if pairs > 0 {
            distinguishing.push(point);
        }
        if pairs > best {
            best = pairs;
            next = Some(point);
        }
    }
    let chosen = if s.groups.len() == 1 {
        s.first.clone()
    } else {
        None
    };
    let mut deps = vec![];
    if let Some(t) = &chosen {
        fn collect(t: &Term, lib: &[Entry], deps: &mut Vec<usize>) {
            for (i, c) in t.1.iter().enumerate() {
                if t.0 == "apply" && i == 2 {
                    deps.push(lib.iter().position(|e| Arc::ptr_eq(c, &e.term)).unwrap() + 1)
                } else {
                    collect(c, lib, deps)
                }
            }
        }
        collect(t, lib, &mut deps);
    }
    let responses = (s.groups.len() <= 64).then(|| s.groups.keys().collect::<Vec<_>>());
    Ok((
        chosen.clone(),
        json!({"responses":responses,"ops":ops,"tried":s.tried,"straight":straight,"conditional":before-straight,"repetitions":s.tried-before,"checks":s.checks,"visits":s.visits,
    "matches":s.matched,"partial":s.partial,"signatures":s.groups.len(),"next":next,"pairs":best,"distinguishing":distinguishing,
    "definition":chosen.map(|t|t.display()),"dependencies":deps}),
    ))
}
