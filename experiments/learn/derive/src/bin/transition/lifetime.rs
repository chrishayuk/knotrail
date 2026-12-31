//! INVENT-006. Candidate-independent stopping checks and a change of grammar.
use super::*;
#[derive(Default, Deserialize, Copy, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Strategy {
    #[default]
    Project,
    Early,
    Plain,
}
pub(super) type Projection = [i64; 3];
pub(super) fn diagonal(sig: &[i64]) -> Projection {
    [sig[48], sig[40], sig[32]]
}

// Every permitted port binding is identical on the diagonal. This superset
// includes partial programs that would fail a full-grid qualification.
pub(super) fn possible(pool: &BTreeSet<Projection>, goal: Projection) -> bool {
    if pool.contains(&goal) {
        return true;
    }
    pool.iter().any(|k| {
        [true, false].into_iter().any(|minus| {
            let mut r = [0; 3];
            for i in 0..3 {
                let Some(v) = (if minus {
                    k[i].checked_sub(goal[i])
                } else {
                    goal[i].checked_sub(k[i])
                }) else {
                    return false;
                };
                r[i] = v;
            }
            pool.contains(&r)
        })
    })
}
pub(super) fn project(
    bank: &Bank,
    parents: &[usize],
    lib: &[invention::Caller],
    initial: &Index,
) -> (BTreeSet<Projection>, u64) {
    let mut signatures: BTreeSet<_> = initial.0.keys().map(|s| diagonal(s)).collect();
    let mut visits = 0;
    for &id in parents {
        'next: for c in lib {
            let mut sig = [0; 3];
            for (i, x) in [6, 5, 4].into_iter().enumerate() {
                let (v, w) = run(
                    &c.steps[..c.n],
                    Some(&bank.defs[id].machine),
                    c.seed,
                    [x, x],
                    96,
                    None,
                    None,
                );
                visits += w as u64;
                let Some(z) = v else { continue 'next };
                sig[i] = z;
            }
            signatures.insert(sig);
        }
    }
    (signatures, visits)
}
// Adapt RESIDUAL to equality errors, enumerating both signs of all
// one- and two-bit conditions. Exact integer arithmetic and frozen cutoff.
fn signal(index: &Index, t: &[i64]) -> (u64, u64) {
    let errors = index
        .0
        .keys()
        .map(|sig| {
            sig.iter()
                .zip(t)
                .enumerate()
                .fold(0u64, |mask, (i, (a, b))| mask | (u64::from(a != b) << i))
        })
        .min_by_key(|m| m.count_ones())
        .unwrap();
    let n = u64::from(errors.count_ones());
    let mut best = 0;
    for a in 1u32..64 {
        if a.count_ones() > 2 {
            continue;
        }
        for v in 0..64 {
            if v & !a != 0 {
                continue;
            }
            let mut k = 0;
            let mut hit = 0;
            for i in 0..49 {
                if (((i / 7) << 3) + (i % 7)) & a == v {
                    k += 1;
                    hit += (errors >> i) & 1;
                }
            }
            if k > 0 && k < 49 && hit * 49 > k * n {
                best = best.max((hit * 49 - k * n).pow(2) / (k * (49 - k) * n.max(1)))
            }
        }
    }
    (n, best)
}

fn extend(
    index: &Index,
    old: &Index,
    target: &[i64],
    bank: &Bank,
    trial: &mut Trial,
    task: usize,
    strategy: Strategy,
) -> Result<J> {
    let mut best = None;
    let mut lowest = usize::MAX;
    let mut probes = 0;
    let helpers: BTreeSet<_> = old
        .0
        .values()
        .filter(|l| bank.defs[l.id].prior.is_none())
        .map(|l| l.id)
        .collect();
    let mut visits = 0;
    let mut plain = 0;
    let mut tested = 0;
    for transform in std::iter::once(None).chain(
        helpers
            .into_iter()
            .flat_map(|id| [Some((id, 0)), Some((id, 1))]),
    ) {
        if transform.is_some() && strategy == Strategy::Plain {
            return Ok(json!({"probes":plain}));
        }
        if transform.is_some() && best.is_some() && probes == plain {
            break;
        }
        'third: for (k, &third) in &old.0 {
            let mut residual = vec![];
            let mut work = 0;
            tested += 1;
            for (i, (&a, &t)) in k.iter().zip(target).enumerate() {
                let val = if let Some((id, axis)) = transform {
                    let (p, fuel, seed) = &bank.defs[id].machine;
                    let (v, w) = run(
                        p,
                        None,
                        *seed,
                        [[i / 7, i % 7][axis] as i64, a],
                        *fuel,
                        None,
                        None,
                    );
                    visits += w;
                    work += w;
                    let Some(z) = v else { continue 'third };
                    z
                } else {
                    a
                };
                let Some(r) = t.checked_sub(val) else {
                    continue 'third;
                };
                residual.push(r);
            }
            let (found, n, _) = index.solve(&residual, true);
            probes += n;
            if let Some(p) = found {
                let cost = p.cost() + 49 + third.visits + work;
                if cost < lowest {
                    best = Some((p, third, transform));
                    lowest = cost
                }
            }
        }
        if transform.is_none() {
            plain = probes;
        }
    }
    let Some((p, third, transform)) = best else {
        return Ok(json!({"probes":probes,"plain":plain,"visits":visits,"tested":tested}));
    };
    let Some(right) = p.right else {
        return Err("unexpected shallow solution".into());
    };
    trial.roots += 1;
    let root = trial.roots;
    let mut row = vec![];
    bank.include(p, &mut trial.used);
    trial.used.insert(third.id);
    trial.used.extend(bank.defs[third.id].prior);
    for (i, l) in [p.left, right, third].iter().enumerate() {
        row.push(edge(root, i as Id, head(l.id), "invoke", &[])?);
    }
    if let Some((id, _)) = transform {
        row.push(edge(root, 3, head(id), "transform", &[])?);
        trial.used.insert(id);
    }
    trial.edits.push(Edit::PutNode(
        root,
        Body::new(
            if p.minus { "diff3" } else { "sum3" },
            root,
            &[
                ("task", Value::Uint(task as Id)),
                ("arm", Value::Text("reopened")),
                ("left", Value::Uint(p.left.port as Id)),
                ("right", Value::Uint(right.port as Id)),
                ("third", Value::Uint(third.port as Id)),
                (
                    "axis",
                    Value::Uint(transform.map_or(2, |(_, axis)| axis) as Id),
                ),
            ],
        )?,
    ));
    trial.edits.push(Edit::SetRow(root, row));
    Ok(
        json!({"root":root,"cost":lowest,"plan":p,"third":third,"probes":probes,"transform":transform,"plain":plain,"visits":visits,"tested":tested}),
    )
}
pub(super) fn study(
    path: &Path,
    tasks: Vec<Vec<i64>>,
    probes: Vec<Vec<i64>>,
    strategy: Strategy,
) -> Result<J> {
    if path.exists()
        || tasks.is_empty()
        || tasks.len() > 64
        || probes.len() > 256
        || tasks.iter().chain(&probes).any(|t| t.len() != 49)
    {
        return Err("fresh path and complete grids required".into());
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
    let mut visits = s.stats.visits;
    let mut passes = 0;
    let mut checked = None;
    let mut screening = vec![];
    for (i, t) in tasks.iter().enumerate() {
        let old = Index::build(&bank, &retained);
        let mut sel = old.solve(t, true);
        let mut n = sel.1;
        let mut stage = "retained";
        if sel.0.is_none() {
            stage = "cache";
            sel = index.solve(t, true);
            n += sel.1
        }
        let mut extra = J::Null;
        let mut tests = J::Null;
        if sel.0.is_none() {
            tests = json!(signal(&index, t));
            // Compare projection against scanning the remaining offers when
            // at least one caller catalogue has already been bought.
            if passes > 0 && strategy == Strategy::Early {
                extra = extend(&index, &old, t, &bank, &mut trial, i, strategy)?;
            }
            if extra.get("root").is_some() {
                stage = "early"
            } else {
                if passes > 0 && checked.is_none() {
                    let (pool, work) = project(&bank, &todo, &lib, &index);
                    checked = Some((pool, work, todo.len()));
                }
                if checked
                    .as_ref()
                    .is_some_and(|(pool, _, _)| !possible(pool, diagonal(t)))
                {
                    stage = "stop";
                    if strategy != Strategy::Early {
                        extra = extend(&index, &old, t, &bank, &mut trial, i, strategy)?;
                    }
                } else {
                    stage = "expand";
                    todo.sort_by_key(|id| !retained.contains(id));
                    while !todo.is_empty() {
                        let id = todo.remove(0);
                        let out = invention::test_parent(&[], bank.defs[id].machine.clone(), &lib);
                        visits += out.stats.visits;
                        passes += 1;
                        for (_, p, seed) in out.groups.values() {
                            active.insert(bank.add((p.clone(), 96, *seed), Some(id)));
                        }
                        index = Index::build(&bank, &active);
                        sel = index.solve(t, true);
                        n += sel.1;
                        if sel.0.is_some() {
                            break;
                        }
                    }
                }
            }
        }
        if let Some(p) = sel.0 {
            bank.include(p, &mut retained)
        }
        let choice = trial.record(&bank, i, "original", sel)?;
        steps.push(json!({"stage":stage,"signal":tests,"old":choice,"new":extra,"passes":passes,"visits":visits+bank.visits,"probes":n}));
    }
    let primary = start.elapsed().as_micros();
    if strategy == Strategy::Early {
        let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
        return Ok(
            json!({"ok":true,"pin":pin,"bodies":bodies,"steps":steps,"primary":visits+bank.visits,"projection":checked.map_or(0,|(_,work,_)|work),"us":primary}),
        );
    }
    let (pool, work, offers) = checked.ok_or("no screening opportunity")?;
    let savings = visits + bank.visits;
    // Controls below have no path into the primary sequence.
    for t in &probes {
        let (count, strength) = signal(&index, t);
        screening.push(json!({"cached":index.solve(t,true).0.is_some(),"count":count,"strength":strength,"allow":possible(&pool,diagonal(t))}));
    }
    for &id in &todo {
        let out = invention::test_parent(&[], bank.defs[id].machine.clone(), &lib);
        visits += out.stats.visits;
        for (_, p, seed) in out.groups.values() {
            active.insert(bank.add((p.clone(), 96, *seed), Some(id)));
        }
    }
    let all = Index::build(&bank, &active);
    for (t, r) in probes.iter().zip(&mut screening) {
        let found = all.solve(t, true).0.is_some();
        if found && r["allow"] == false {
            return Err("unsound projection".into());
        }
        r["full"] = json!(found);
    }
    for (t, r) in tasks.iter().zip(&mut steps) {
        r["full"] = json!(all.solve(t, true).0.is_some());
    }
    let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
    Ok(
        json!({"ok":true,"pin":pin,"bodies":bodies,"generated":generated,"per_parent":lib.len(),"steps":steps,"screen":screening,"offers":offers,"projected":pool.len(),"primary":savings,"projection":work,"exhaustive":visits+bank.visits,"us":[primary,start.elapsed().as_micros()]}),
    )
}

// A supplied grant can only name a callee reachable from the chosen root.
// Count finite capabilities, without committing any new child.
pub(super) fn offspring(
    path: &Path,
    pin: String,
    root: Id,
    enabled: Vec<Id>,
    limit: usize,
    tasks: Vec<Vec<i64>>,
    shuffle: Option<u64>,
) -> Result<J> {
    let store = Repository::open(path, Durability::Device)?.load(Verify::Now)?;
    let g = reopen(&store, &pin)?;
    let mut stack = vec![root];
    let mut seen = BTreeSet::new();
    let mut allowed = BTreeSet::new();
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        for u in g.row(n)?.uses() {
            if u.record.label == "callee" {
                allowed.insert(u.target);
            }
            stack.push(u.target);
        }
    }
    if tasks.len() > 256
        || tasks.iter().any(|s| s.len() != 49)
        || limit == 0
        || enabled.len() > 16
        || enabled.iter().any(|e| !allowed.contains(e))
        || enabled.iter().collect::<BTreeSet<_>>().len() != enabled.len()
    {
        return Err("invalid scope".into());
    }
    let (mut lib, generated) = invention::caller_catalogue();
    if let Some(mut seed) = shuffle {
        for n in (2..=lib.len()).rev() {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            lib.swap(n - 1, (seed >> 32) as usize % n);
        }
    }
    let mut all = BTreeSet::new();
    let mut receipts = vec![];
    for id in &enabled {
        let m = load_at(&g, id.checked_sub(1).ok_or("head")?, 0)?;
        let outcomes = invention::test_parent(&[], m, &lib[..limit.min(lib.len())]);
        let count = all.len();
        all.extend(outcomes.groups.into_keys());
        receipts.push(json!({"definition":id,"stats":outcomes.stats,"added":all.len()-count}));
    }
    let exact: Vec<_> = tasks.iter().map(|s| all.contains(s)).collect();
    let mut physical = vec![];
    for signature in &all {
        for v in signature {
            physical.extend_from_slice(&v.to_le_bytes());
        }
    }
    Ok(
        json!({"ok":true,"available":allowed,"granted":enabled,"generated":generated,"receipts":receipts,"total":all.len(),"fits":exact,"fingerprint":hex(knotrail::pin(&physical))}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_preserves_every_representable_join() {
        let signatures = BTreeSet::from([[5, 3, 2], [-7, 2, 3], [1, 0, -1]]);
        for a in &signatures {
            assert!(possible(&signatures, *a));
            for b in &signatures {
                assert!(possible(&signatures, std::array::from_fn(|i| a[i] + b[i])));
                assert!(possible(&signatures, std::array::from_fn(|i| a[i] - b[i])));
            }
        }
        assert!(!possible(&signatures, [42, 42, 42]));
        assert!(!possible(&signatures, [i64::MAX, i64::MIN, 0]));
    }
    #[test]
    fn ports_agree_only_on_diagonal() {
        let g = grid();
        for [a, b] in PORTS {
            for i in [48, 40, 32] {
                assert_eq!(g[i][a], g[i][b])
            }
        }
    }
}
