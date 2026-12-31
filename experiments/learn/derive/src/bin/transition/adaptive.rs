//! INVENT-007. Compare extensions on the training signatures alone.
use super::*;
use lifetime::{diagonal, possible, project};
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Policy {
    Adaptive,
    Extend,
    Fixed,
    Wide,
}

pub(super) fn evaluate_join(
    g: &Graph<'_>,
    root: Id,
    inputs: &[[i64; 2]],
    cut: Option<Id>,
    content: &str,
) -> Result<J> {
    let row = g.row(root)?;
    let refs = row.uses().iter().map(|u| u.target).collect::<Vec<_>>();
    if !(2..=3).contains(&refs.len()) || refs.iter().any(|id| *id >= root) {
        return Err("join order".into());
    }
    let mut memo = BTreeMap::new();
    let mut deps = BTreeSet::new();
    for &id in &refs {
        if memo.contains_key(&id) {
            continue;
        }
        let r = evaluate(g, id, inputs, cut, content, false)?;
        for d in r["dependencies"].as_array().ok_or("dependencies")? {
            deps.insert(d.as_u64().ok_or("definition")?);
        }
        memo.insert(id, r);
    }
    if cut.is_some_and(|c| !deps.contains(&c)) {
        return Err("unknown callee".into());
    }
    let mut rows = vec![];
    for (i, _) in inputs.iter().enumerate() {
        let mut trace = vec![];
        let mut answer = Some(0i64);
        let mut work = 0u64;
        for (j, &id) in refs.iter().enumerate() {
            let a = &memo[&id]["answers"][i];
            let shared = refs[..j].contains(&id);
            // One virtual write and one read on a repeated reference.
            work += u64::from(j != 0)
                + if shared {
                    2
                } else {
                    a[1].as_u64().ok_or("work")?
                };
            answer = answer
                .zip(a[0].as_i64())
                .and_then(|(a, b)| a.checked_add(b));
            trace.push(json!({"use":4*root+j as Id,"producer":id,"reuse":shared,"value":a[0],"calls":if shared{J::Null}else{a[2].clone()}}))
        }
        rows.push(json!([answer, work, trace]));
    }
    Ok(json!({"ok":true,"content":content,"answers":rows,"dependencies":deps,"ordered":refs}))
}

#[derive(Clone, Copy)]
struct Candidate {
    residual: Plan,
    term: Leaf,
    transform: Option<(usize, usize)>,
    repeated: bool,
    cost: usize,
    work: usize,
}
impl Candidate {
    fn emit(self, trial: &mut Trial, bank: &Bank, task: usize, share: bool) -> Result<J> {
        let base = trial.record(bank, task, "residual", (Some(self.residual), 0, 1))?;
        let mut refs = vec![base["root"].as_u64().ok_or("residual")?];
        trial.used.insert(self.term.id);
        trial.used.extend(bank.defs[self.term.id].prior);
        for i in 0..=usize::from(self.repeated) {
            if i == 1 && share {
                refs.push(refs[1]);
                break;
            }
            trial.roots += 1;
            let mid = trial.roots;
            let mut edges = vec![edge(mid, 0, head(self.term.id), "invoke", &[])?];
            if let Some((id, _)) = self.transform {
                trial.used.insert(id);
                edges.push(edge(mid, 1, head(id), "transform", &[])?)
            }
            trial.edits.push(Edit::PutNode(
                mid,
                Body::new(
                    "derived",
                    mid,
                    &[
                        ("task", Value::Uint(task as Id)),
                        ("axis", Value::Uint(self.transform.map_or(2, |v| v.1 as Id))),
                        ("left", Value::Uint(self.term.port as Id)),
                    ],
                )?,
            ));
            trial.edits.push(Edit::SetRow(mid, edges));
            refs.push(mid);
        }
        trial.roots += 1;
        let root = trial.roots;
        trial.edits.push(Edit::PutNode(
            root,
            Body::new("attach", root, &[("task", Value::Uint(task as Id))])?,
        ));
        let edges = refs
            .iter()
            .enumerate()
            .map(|(i, &target)| edge(root, i as Id, target, "invoke", &[]))
            .collect::<Result<Vec<_>>>()?;
        trial.edits.push(Edit::SetRow(root, edges));
        let cost = if share {
            self.cost - self.work + 98
        } else {
            self.cost
        };
        Ok(
            json!({"root":root,"ordered":refs,"cost":cost,"plan":self.residual,"term":self.term,"transform":self.transform,"shared":share,"repeated":self.repeated,"intermediate_visits":self.work}),
        )
    }
}

fn residual(target: &[i64], term: &[i64], twice: bool) -> Option<Vec<i64>> {
    target
        .iter()
        .zip(term)
        .map(|(&t, &z)| {
            let r = t.checked_sub(z)?;
            if twice {
                r.checked_sub(z)
            } else {
                Some(r)
            }
        })
        .collect()
}

// Extensions consume one or two references to a retained result, with
// optional transformation by an earlier branch. Retain a winner per route.
fn propose(
    index: &Index,
    old: &Index,
    bank: &Bank,
    target: &[i64],
    policy: Policy,
    log: &mut Vec<J>,
) -> Vec<Candidate> {
    let helpers = old
        .0
        .values()
        .filter(|l| bank.defs[l.id].prior.is_none())
        .map(|l| l.id)
        .collect::<BTreeSet<_>>();
    let signatures = index.0.keys().map(|s| diagonal(s)).collect();
    let mut best = [None; 4];
    let mut probes = [0usize; 4];
    let mut tested = [0usize; 4];
    let mut visits = [0usize; 2];
    let mut fits = [0usize; 4];
    let mut screened = [0usize; 4];
    for transform in std::iter::once(None).chain(
        helpers
            .into_iter()
            .flat_map(|i| [Some((i, 0)), Some((i, 1))]),
    ) {
        let family = usize::from(transform.is_some());
        'next: for (k, &term) in &old.0 {
            let mut work = term.visits;
            let mut values = k.clone();
            if let Some((id, axis)) = transform {
                let (p, fuel, seed) = &bank.defs[id].machine;
                for (j, v) in values.iter_mut().enumerate() {
                    let (z, w) = run(
                        p,
                        None,
                        *seed,
                        [[j / 7, j % 7][axis] as i64, *v],
                        *fuel,
                        None,
                        None,
                    );
                    visits[family] += w;
                    work += w;
                    let Some(a) = z else { continue 'next };
                    *v = a;
                }
            }
            for repeated in [false, true] {
                let i = 2 * family + usize::from(repeated);
                tested[i] += 1;
                let Some(r) = residual(target, &values, repeated) else {
                    continue;
                };
                if policy == Policy::Adaptive && !possible(&signatures, diagonal(&r)) {
                    screened[i] += 1;
                    continue;
                }
                let (winner, n, _) = index.solve(&r, true);
                probes[i] += n;
                if let Some(p) = winner {
                    fits[i] += 1;
                    let cost = p.cost() + (49 + work) * (1 + usize::from(repeated));
                    let item = Candidate {
                        residual: p,
                        term,
                        transform,
                        repeated,
                        cost,
                        work,
                    };
                    let rank = |c: Candidate| {
                        if repeated {
                            match policy {
                                Policy::Adaptive => c.cost - c.work.saturating_sub(98),
                                Policy::Wide => c.cost - c.work + 98,
                                _ => c.cost,
                            }
                        } else {
                            c.cost
                        }
                    };
                    if best[i].is_none_or(|b| rank(b) > rank(item)) {
                        best[i] = Some(item);
                    }
                }
            }
        }
        if policy == Policy::Extend && best.iter().any(Option::is_some) {
            break;
        }
    }
    for (i, route) in ["extra", "repeat", "transform", "repeat_transform"]
        .into_iter()
        .enumerate()
    {
        log.push(json!({"route":route,"tested":tested[i],"screened":screened[i],"probes":probes[i],"visits":if i%2==0{visits[i/2]}else{0},"fits":fits[i],"result":if tested[i]==0{"not_tested"}else if fits[i]==0{"miss"}else{"fit"}}))
    }
    best.into_iter().flatten().collect()
}

pub(super) fn fit(path: &Path, tasks: Vec<Vec<i64>>, strategy: Policy, budget: usize) -> Result<J> {
    if path.exists()
        || !(1..=48).contains(&tasks.len())
        || tasks.iter().any(|t| t.len() != 49)
        || budget > 14
    {
        return Err("fresh path, 1..48 grids and budget 0..14".into());
    }
    let start = Instant::now();
    let s = enumerate(false);
    let mut bank = Bank::default();
    let mut active: BTreeSet<_> = s
        .groups
        .values()
        .map(|(_, p, seed)| bank.add((p.clone(), 96, *seed), None))
        .collect();
    let mut todo = features(&s)
        .into_iter()
        .map(|m| bank.add(m, None))
        .collect::<Vec<_>>();
    let (lib, generated) = invention::caller_catalogue();
    let mut index = Index::build(&bank, &active);
    let mut retained = BTreeSet::new();
    let mut trial = Trial::default();
    let mut steps = vec![];
    let mut passes = 0;
    let mut projection = None;
    for (task, t) in tasks.iter().enumerate() {
        let old = Index::build(&bank, &retained);
        let mut log = vec![];
        let mut winner = J::Null;
        let mut choice = None;
        let mut original = "unresolved";
        let mut reason = "no_fit";
        let available = retained.clone();
        let mut sel = index.solve(t, true);
        log.push(json!({"route":"cache","probes":sel.1,"matches":sel.2,"result":if sel.0.is_some(){"fit"}else{"miss"}}));
        if sel.0.is_none() && strategy != Policy::Fixed && !old.0.is_empty() {
            for c in propose(&index, &old, &bank, t, strategy, &mut log) {
                for shared in [false, true] {
                    if shared && !c.repeated {
                        continue;
                    }
                    let receipt = c.emit(&mut trial, &bank, task, shared)?;
                    let allowed = !c.repeated
                        || match strategy {
                            Policy::Extend => !shared,
                            Policy::Wide => shared,
                            _ => true,
                        };
                    if allowed
                        && winner["cost"]
                            .as_u64()
                            .is_none_or(|v| v > receipt["cost"].as_u64().unwrap())
                    {
                        winner = receipt.clone();
                        choice = Some(c.residual);
                        reason = "least_training_visits";
                    }
                    log.push(json!({"route":"implementation","allowed":allowed,"result":"fit","root":receipt["root"],"details":receipt}));
                }
            }
        }
        if sel.0.is_none() && winner.is_null() {
            todo.sort_by_key(|id| !retained.contains(id));
            while !todo.is_empty() && passes < budget {
                let prior = todo.remove(0);
                let exp = invention::test_parent(&[], bank.defs[prior].machine.clone(), &lib);
                passes += 1;
                for (_, p, seed) in exp.groups.values() {
                    active.insert(bank.add((p.clone(), 96, *seed), Some(prior)));
                }
                index = Index::build(&bank, &active);
                sel = index.solve(t, true);
                log.push(json!({"route":"caller","parent":prior,"probes":sel.1,"matches":sel.2,"visits":exp.stats.visits,"attempts":exp.stats.candidates,"result":if sel.0.is_some(){"fit"}else{"miss"}}));
                if sel.0.is_some() {
                    break;
                }
            }
        }
        if let Some(p) = sel.0 {
            original = "fit";
            reason = "original_grammar";
            bank.include(p, &mut retained);
            winner = trial.record(&bank, task, "original", sel)?;
            winner["ordered"] = json!(p.leaves().map(|v| head(v.id)).collect::<Vec<_>>());
        } else if todo.is_empty() {
            original = "exhausted"
        } else if strategy == Policy::Adaptive {
            let mut visits = 0;
            if projection.is_none() {
                let (pool, w) = project(&bank, &todo, &lib, &index);
                projection = Some(pool);
                visits = w;
            }
            let pool = projection.as_ref().unwrap();
            let possible = possible(pool, diagonal(t));
            if !possible {
                original = "impossible_projection"
            } else if passes == budget {
                original = "budget"
            }
            log.push(json!({"route":"original_certificate","visits":visits,"result":original,"diagonal":diagonal(t),"triples":pool.len()}));
        } else if passes == budget {
            original = "budget"
        }
        if winner.is_null() {
            reason = original;
        } else if let Some(p) = choice {
            bank.include(p, &mut retained);
        }
        steps.push(json!({"task":task,"evidence":(1000+49*task..1049+49*task).collect::<Vec<_>>(),"original":original,"reason":reason,"available":available,"alternatives":log,"selected":winner,"passes":passes}));
    }
    let visits = s.stats.visits as u64
        + bank.visits as u64
        + steps
            .iter()
            .flat_map(|s| s["alternatives"].as_array().unwrap())
            .filter_map(|a| a["visits"].as_u64())
            .sum::<u64>();
    let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
    Ok(
        json!({"ok":true,"pin":pin,"strategy":strategy,"budget":budget,"steps":steps,"bodies":bodies,"visits":visits,"initial":s.stats,"bank":bank.visits,"caller_generated":generated,"us":start.elapsed().as_micros()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_uses_preserve_ordered_intermediates() {
        assert_eq!(residual(&[3, 8], &[1, 5], true), Some(vec![1, -2]));
        assert_eq!(residual(&[i64::MAX], &[-1], false), None);
        assert_eq!(residual(&[i64::MIN + 1], &[1], true), None);
    }
    #[test]
    fn residual_projection_is_necessary() {
        let a: Vec<_> = (0..49).map(|n| n - 20).collect();
        let b: Vec<_> = (0..49).map(|n| n * n).collect();
        let pool = BTreeSet::from([diagonal(&a), diagonal(&b)]);
        let t: Vec<_> = a.iter().zip(&b).map(|(x, y)| x - y + 14).collect();
        let r = residual(&t, &[7; 49], true).unwrap();
        assert!(possible(&pool, diagonal(&r)));
    }
}
