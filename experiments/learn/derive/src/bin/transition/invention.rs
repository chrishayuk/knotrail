//! Joint discovery under the existing transition machine instruction semantics.
use super::*;
type Machine = (Program, usize, i64);
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Study {
    Reuse {
        pin: String,
        examples: Vec<[i64; 3]>,
        inputs: Vec<[i64; 2]>,
    },
    Audit {
        pin: String,
        inputs: Vec<[i64; 2]>,
    },
    Freeze {
        pins: Vec<String>,
        history: Vec<Vec<[i64; 3]>>,
    },
    Sweep {
        pins: Vec<String>,
        examples: Vec<[i64; 3]>,
        inputs: Vec<[i64; 2]>,
    },
    Evaluate {
        pins: Vec<String>,
        examples: Vec<[i64; 3]>,
        inputs: Vec<[i64; 2]>,
    },
    Joint {
        lessons: Vec<[i64; 3]>,
        commit: bool,
        #[serde(default)]
        last_equal: bool,
        #[serde(default)]
        retry: bool,
    },
}
fn space(cycles: bool) -> Search {
    Search {
        cycles,
        fuel: 96,
        sources: 6,
        unit: true,
        pool: (0..7).flat_map(|x| (0..7).map(move |y| [x, y])).collect(),
        ..Default::default()
    }
}
fn all(s: &mut Search, mut visit: impl FnMut(&mut Search, &[Step])) {
    for seed in 0..=1 {
        s.seed = seed;
        for n in 1..=3 {
            s.enumerate(n, &mut visit)
        }
    }
}
fn validate(examples: &[[i64; 3]]) -> Result<()> {
    if !(1..=128).contains(&examples.len()) {
        return Err("lesson count".into());
    }
    for axis in 0..2 {
        if !examples.iter().any(|a| {
            examples
                .iter()
                .any(|b| a[axis] == b[axis] && a[1 - axis] != b[1 - axis] && a[2] != b[2])
        }) {
            return Err("need evidence for both inputs".into());
        }
    }
    Ok(())
}
// Necessary static conditions. A live input must be read somewhere to affect a returned scalar.
fn viable(p: &[Step]) -> bool {
    let mut deps = 0;
    let mut writes = false;
    let mut call = false;
    for a in p {
        if a.op != 1 {
            deps |= 1 << a.dst;
        }
        if a.op != 0 {
            writes |= a.dst == 2;
            deps |= 1 << a.src;
        }
        call |= a.op == 4;
    }
    call && writes && deps & 9 != 0 && deps & 18 != 0
}
#[derive(Clone)]
pub(super) struct Caller {
    pub(super) steps: [Step; 3],
    pub(super) n: usize,
    pub(super) seed: i64,
}
fn callers() -> Vec<Caller> {
    caller_catalogue().0
}
pub(super) fn caller_catalogue() -> (Vec<Caller>, usize) {
    let mut generated = 0;
    let mut s = space(true);
    s.prior = Some((vec![], 96, 0));
    let mut out = Vec::new();
    all(&mut s, |s, p| {
        generated += 1;
        if viable(p) {
            let mut steps = [Step::default(); 3];
            steps[..p.len()].copy_from_slice(p);
            out.push(Caller {
                steps,
                n: p.len(),
                seed: s.seed,
            })
        }
    });
    (out, generated)
}
pub(super) fn test_parent(examples: &[[i64; 3]], prior: Machine, library: &[Caller]) -> Search {
    let mut s = space(true);
    s.lessons = examples.to_vec();
    s.prior = Some(prior);
    for a in library {
        s.seed = a.seed;
        s.test(&a.steps[..a.n])
    }
    s
}
fn joint(
    path: &Path,
    lessons: Vec<[i64; 3]>,
    commit: bool,
    last_equal: bool,
    retry: bool,
) -> Result<J> {
    validate(&lessons)?;
    let mut base = space(true);
    base.lessons = lessons.clone();
    all(&mut base, Search::test);
    let mut helpers = space(true);
    helpers.last_equal = last_equal;
    all(&mut helpers, Search::test);
    let lib = callers();
    let mut stats = Stats::default();
    let mut eligible = vec![];
    let mut partial = vec![];
    let mut groups = BTreeMap::new();
    // Keep a stable reduction order independent of worker scheduling.
    let bank: Vec<_> = helpers
        .groups
        .values()
        .map(|(_, h, i)| (h.clone(), 96, *i))
        .collect();
    let mut results = std::thread::scope(|scope| {
        let handles: Vec<_> = bank
            .chunks(bank.len().div_ceil(3))
            .map(|chunk| {
                let examples = &lessons;
                let candidates = &lib;
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|prior| test_parent(examples, prior.clone(), candidates))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("search thread"))
            .collect::<Vec<_>>()
    });
    for (k, s) in results.drain(..).enumerate() {
        let h = &bank[k].0;
        stats.candidates += s.stats.candidates;
        stats.fitted += s.stats.fitted;
        stats.total += s.stats.total;
        stats.visits += s.stats.visits;
        if s.groups.is_empty() && s.stats.fitted > 0 {
            partial.push(k);
        }
        if !s.groups.is_empty() {
            eligible.push(k)
        }
        for (key, (cost, p, init)) in s.groups {
            let rank = (p.len() + h.len(), cost, k);
            let entry = groups.entry(key).or_insert_with(|| (rank, p.clone(), init));
            if rank < entry.0 {
                *entry = (rank, p, init)
            }
        }
    }
    let mut answer = json!({"ok":true,"direct":base.stats,"generation":helpers.stats,"retained":helpers.groups.len(),
 "per_helper":lib.len(),"tested":stats.candidates,"fitted":stats.fitted,"total":stats.total,"visits":stats.visits,
 "eligible":eligible,"signatures":groups.len()});
    if retry && groups.is_empty() && !partial.is_empty() {
        let mut other = space(true);
        other.last_equal = !last_equal;
        all(&mut other, Search::test);
        let mut trials = vec![];
        for k in partial {
            let (sig, (cost, h, seed)) = other.groups.iter().nth(k).unwrap();
            let old = helpers.groups.get_mut(sig).ok_or("missing signature")?;
            if old.0 != *cost {
                return Err("different grid costs".into());
            }
            let prior = (h.clone(), 96, *seed);
            let s = test_parent(&lessons, prior.clone(), &lib);
            let costs = other
                .pool
                .iter()
                .map(|&q| [execute(&bank[k], q).1, execute(&prior, q).1])
                .collect::<Vec<_>>();
            trials.push(json!({"id":k,"before":bank[k],"after":prior,"paired_grid_visits":costs,"stats":s.stats}));
            *old = (*cost, h.clone(), *seed);
            for (key, (work, p, init)) in s.groups {
                let rank = (p.len() + h.len(), work, k);
                let entry = groups.entry(key).or_insert_with(|| (rank, p.clone(), init));
                if rank < entry.0 {
                    *entry = (rank, p, init)
                }
            }
        }
        answer["retry"] =
            json!({"generation":other.stats,"trials":trials,"signatures":groups.len()});
    }
    if groups.len() > 1 {
        let mut best = 0;
        for (i, point) in base.pool.iter().enumerate() {
            let mut counts = BTreeMap::new();
            let mut pairs = 0u64;
            for (n, row) in groups.keys().enumerate() {
                let same = counts.entry(row[i]).or_insert(0u64);
                pairs += n as u64 - *same;
                *same += 1;
            }
            if pairs > best {
                answer["next"] = json!(point);
                best = pairs;
            }
        }
    }
    if groups.len() == 1 && base.stats.total == 0 {
        let ((_, work, k), p, seed) = groups.values().next().unwrap();
        let (_, h, init) = helpers.groups.values().nth(*k).unwrap();
        answer["selection"] =
            json!({"index":k,"helper":h,"init":init,"caller":p,"seed":seed,"pool_visits":work});
        if retry && answer.get("retry").is_some() {
            // Hold the successful caller fixed, vary only the implementation and child fuel.
            let mut old = bank[*k].clone();
            let mut paired = vec![];
            for &pt in &base.pool {
                let mut log = vec![];
                old.1 = 96;
                let before = run(p, Some(&old), *seed, pt, 96, None, Some(&mut log));
                let after = run(p, Some(&(h.clone(), 96, *init)), *seed, pt, 96, None, None);
                old.1 = 32768;
                let expanded = run(p, Some(&old), *seed, pt, 96, None, None);
                let failed = log.iter().find(|r| r.is_object() && r["answer"].is_null());
                paired.push(json!({"point":pt,"before":before,"after":after,"larger_child_budget":expanded,"failed":failed}));
            }
            answer["counterfactual"] = json!(paired);
        }
        if commit {
            let mut evidence = space(true);
            evidence.indirect = true;
            evidence.lessons = lessons;
            let parent = save(path, h, &evidence, *init, None)?;
            let pin = save(path, p, &base, *seed, Some(&parent))?;
            answer["helper"] = json!(parent);
            answer["pin"] = json!(pin);
        }
    }
    Ok(answer)
}
pub(super) fn process(path: &Path, r: Study) -> Result<J> {
    match r {
        Study::Sweep {
            pins,
            examples,
            inputs,
        } => {
            validate(&examples)?;
            if inputs.is_empty() || inputs.len() > 1024 {
                return Err("panel size".into());
            }
            let bank = catalogue(path, &pins)?;
            let original = callers();
            let mut reports = vec![];
            for seed in 1..=16 {
                let mut lib = original.clone();
                shuffle(&mut lib, seed);
                let mut row = Vec::new();
                for m in &bank {
                    let s = test_parent(&examples, m.clone(), &lib[..lib.len() / 8]);
                    row.push(describe(&s, &inputs));
                }
                reports.push(row);
            }
            Ok(json!({"ok":true,"reports":reports}))
        }
        Study::Reuse {
            pin,
            examples,
            inputs,
        } => {
            validate(&examples)?;
            if inputs.is_empty() || inputs.len() > 1024 {
                return Err("panel size".into());
            }
            let f = Repository::open(path, Durability::Device)?;
            let st = f.load(Verify::Now)?;
            let g = reopen(&st, &pin)?;
            if g.nodes()?.iter().any(|n| n.id == 11) {
                return Err("expected helper pin".into());
            }
            let mut search = space(true);
            search.prior = Some(load(&g, 0)?);
            search.lessons = examples;
            all(&mut search, Search::test);
            Ok(json!({"ok":true,"pin":pin,"report":describe(&search,&inputs)}))
        }
        Study::Audit { pin, inputs } => audit(path, pin, inputs),
        Study::Freeze { pins, history } => freeze(path, pins, history),
        Study::Evaluate {
            pins,
            examples,
            inputs,
        } => evaluate(path, pins, examples, inputs),
        Study::Joint {
            lessons,
            commit,
            last_equal,
            retry,
        } => joint(path, lessons, commit, last_equal, retry),
    }
}

fn catalogue(path: &Path, pins: &[String]) -> Result<Vec<Machine>> {
    if pins.len() != 8 || pins.iter().collect::<std::collections::BTreeSet<_>>().len() != pins.len()
    {
        return Err("eight distinct acquisitions".into());
    }
    pins.iter()
        .enumerate()
        .map(|(id, pin)| {
            let f = Repository::open(&path.join(id.to_string()), Durability::Device)?;
            let store = f.load(Verify::Now)?;
            let g = reopen(&store, pin)?;
            if g.nodes()?.iter().any(|n| n.id == 11) {
                return Err("expected single definition".into());
            }
            load(&g, 0)
        })
        .collect()
}
fn execute(m: &Machine, input: [i64; 2]) -> (Option<i64>, usize) {
    run(&m.0, None, m.2, input, m.1, None, None)
}
fn direct(examples: &[[i64; 3]]) -> Search {
    let mut base = space(true);
    base.lessons = examples.to_vec();
    all(&mut base, Search::test);
    base
}
fn freeze(path: &Path, pins: Vec<String>, history: Vec<Vec<[i64; 3]>>) -> Result<J> {
    if history.len() != 8 {
        return Err("history length".into());
    }
    let bank = catalogue(path, &pins)?;
    let lib = callers();
    let mut scores = [0; 8];
    let mut receipts = vec![];
    for examples in &history {
        validate(examples)?;
        let base = direct(examples);
        let mut counts = vec![];
        let mut visits = base.stats.visits;
        for (i, m) in bank.iter().enumerate() {
            let t = test_parent(examples, m.clone(), &lib);
            visits += t.stats.visits;
            counts.push(t.groups.len());
            scores[i] += usize::from(base.groups.is_empty() && t.groups.len() == 1);
        }
        receipts.push(json!({"direct":base.groups.len(),"signatures":counts,"visits":visits,"programs":base.stats.candidates+bank.len()*lib.len()}))
    }
    let mut context = vec![];
    let mut variety = vec![];
    let mut work = [0; 2];
    for m in &bank {
        let mut hits = 0;
        for &[x, y, z] in &history.last().unwrap()[..2] {
            let (v, c) = execute(m, [x, y]);
            work[0] += c;
            hits += usize::from(v == Some(z));
        }
        context.push(hits);
        let mut seen = std::collections::BTreeSet::new();
        for pt in &space(true).pool {
            let (v, c) = execute(m, *pt);
            work[1] += c;
            if let Some(z) = v {
                seen.insert(z);
            }
        }
        variety.push(seen.len());
    }
    let choices=(0..8).map(|offset|{
 let recent=(offset+7)%8;
 let pick=|counts:&[usize]|(0..8).map(|j|(offset+j)%8).max_by_key(|i|counts[*i]).unwrap();
 json!({"learned":pick(&scores),"recent":recent,"context":pick(&context),"diversity":pick(&variety)})
 }).collect::<Vec<_>>();
    Ok(
        json!({"ok":true,"pins":pins,"receipts":receipts,"credit":scores,"context":context,"diversity":variety,"context_visits":work[0],"diversity_visits":work[1],"choices":choices}),
    )
}
fn describe(s: &Search, inputs: &[[i64; 2]]) -> J {
    let mut out = json!({"stats":s.stats,"signatures":s.groups.len()});
    if s.groups.len() == 1 {
        let (signature, (cost, p, seed)) = s.groups.iter().next().unwrap();
        let rows = inputs
            .iter()
            .map(|&q| run(p, s.prior.as_ref(), *seed, q, 96, None, None))
            .collect::<Vec<_>>();
        out["signature"] = json!(signature);
        out["grid_cost"] = json!(cost);
        out["rows"] = json!(rows);
        out["program"] = json!(p);
        out["seed"] = json!(seed);
    }
    out
}
fn evaluate(
    path: &Path,
    pins: Vec<String>,
    examples: Vec<[i64; 3]>,
    inputs: Vec<[i64; 2]>,
) -> Result<J> {
    validate(&examples)?;
    if inputs.is_empty() || inputs.len() > 4096 {
        return Err("test dimensions".into());
    }
    let bank = catalogue(path, &pins)?;
    let base = direct(&examples);
    let mut lib = callers();
    // A single fixed permutation across definitions avoids exhausting one seed first.
    shuffle(&mut lib, 19770301);
    let mut rows = vec![];
    for m in bank {
        let mut s = test_parent(&examples, m, &lib[..lib.len() / 8]);
        let limited = describe(&s, &inputs);
        for a in &lib[lib.len() / 8..] {
            s.seed = a.seed;
            s.test(&a.steps[..a.n])
        }
        rows.push(json!({"share":limited,"single":describe(&s,&inputs)}));
    }
    Ok(json!({"ok":true,"pins":pins,"direct":describe(&base,&inputs),"offers":rows}))
}

// Single-parent boundary. The source of each nested invocation must be an actual Core edge.
fn audit(path: &Path, pin: String, inputs: Vec<[i64; 2]>) -> Result<J> {
    if inputs.len() > 1024 {
        return Err("audit limit".into());
    }
    let f = Repository::open(path, Durability::Device)?;
    let store = f.load(Verify::Now)?;
    let g = reopen(&store, &pin)?;
    let prior = load(&g, 0)?;
    let (caller, budget, seed) = load(&g, 10)?;
    let mut reports = vec![];
    for input in inputs {
        let mut log = vec![];
        let (answer, visits) = run(
            &caller,
            Some(&prior),
            seed,
            input,
            budget,
            None,
            Some(&mut log),
        );
        log.retain(J::is_object);
        for row in &mut log {
            let node = 11 + row["site"].as_u64().ok_or("call site")?;
            let calls = g.row(node)?;
            let edge = &calls.uses()[1];
            row["node"] = json!(node);
            row["edge"] = json!(edge.id);
            row["entry"] = json!(edge.target);
        }
        reports.push(json!({"input":input,"answer":answer,"visits":visits,"calls":log}));
    }
    Ok(json!({"ok":true,"pin":pin,"reports":reports}))
}

fn shuffle(lib: &mut [Caller], mut z: u64) {
    for i in (1..lib.len()).rev() {
        z ^= z << 13;
        z ^= z >> 7;
        z ^= z << 17;
        lib.swap(i, (z % (i + 1) as u64) as usize);
    }
}
