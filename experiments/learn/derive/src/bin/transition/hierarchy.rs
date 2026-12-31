//! Variable structure study. Only the anonymous panel of inputs enters enumeration.
use super::*;
#[path = "adaptive.rs"]
mod adaptive;
#[path = "edits.rs"]
mod edits;
#[path = "lifetime.rs"]
mod lifetime;
use std::{collections::BTreeSet, time::Instant};
pub(super) fn grid() -> Vec<[i64; 2]> {
    (0..7).flat_map(|x| (0..7).map(move |y| [x, y])).collect()
}
fn space() -> Search {
    Search {
        cycles: true,
        sources: 6,
        unit: true,
        fuel: 96,
        pool: grid(),
        ..Default::default()
    }
}
type Machine = (Program, usize, i64);
fn features(s: &Search) -> Vec<Machine> {
    let mut out = vec![];
    for (sig, (_, p, seed)) in &s.groups {
        if p.iter()
            .enumerate()
            .any(|(i, a)| a.next[0] <= i || a.op == 0 && a.next[1] <= i)
            && sig.iter().collect::<BTreeSet<_>>().len() >= 14
        {
            out.push((p.clone(), 96, *seed))
        }
    }
    out
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Query {
    Editfit {
        tasks: Vec<Vec<i64>>,
        sets: bool,
        promote: bool,
        share: bool,
        feedback: bool,
    },
    Capture {
        pin: String,
        root: Id,
    },
    Specialise {
        prior: Option<edits::Prior>,
        pin: String,
        root: Id,
        answers: Vec<i64>,
    },
    Adaptive {
        tasks: Vec<Vec<i64>>,
        strategy: adaptive::Policy,
        budget: usize,
    },
    Offspring {
        pin: String,
        root: Id,
        enabled: Vec<Id>,
        limit: usize,
        shuffle: Option<u64>,
        tasks: Vec<Vec<i64>>,
    },
    Lifetime {
        tasks: Vec<Vec<i64>>,
        probes: Vec<Vec<i64>>,
        #[serde(default)]
        strategy: lifetime::Strategy,
    },
    Online {
        tasks: Vec<Vec<i64>>,
        promote: bool,
    },
    Study {
        tasks: Vec<Vec<i64>>,
    },
    Read {
        pin: String,
        root: Id,
        inputs: Vec<[i64; 2]>,
        cut: Option<Id>,
    },
}
const PORTS: [[usize; 2]; 4] = [[0, 1], [1, 0], [0, 0], [1, 1]];
#[derive(Clone, Copy, Debug, Serialize)]
struct Leaf {
    id: usize,
    port: usize,
    visits: usize,
}
#[derive(Clone, Copy, Debug, Serialize)]
struct Plan {
    left: Leaf,
    right: Option<Leaf>,
    minus: bool,
}
impl Plan {
    fn cost(self) -> usize {
        self.left.visits + self.right.map_or(0, |r| 49 + r.visits)
    }
    fn leaves(self) -> impl Iterator<Item = Leaf> {
        std::iter::once(self.left).chain(self.right)
    }
}
struct Definition {
    machine: Machine,
    prior: Option<usize>,
    values: Vec<i64>,
    work: Vec<usize>,
}
#[derive(Default)]
struct Bank {
    defs: Vec<Definition>,
    seen: BTreeMap<String, usize>,
    visits: usize,
}
impl Bank {
    fn add(&mut self, m: Machine, prior: Option<usize>) -> usize {
        let k = format!("{m:?}/{prior:?}");
        if let Some(&id) = self.seen.get(&k) {
            return id;
        }
        let mut values = vec![];
        let mut work = vec![];
        for pt in grid() {
            let (a, v) = run(
                &m.0,
                prior.map(|p| &self.defs[p].machine),
                m.2,
                pt,
                96,
                None,
                None,
            );
            values.push(a.expect("total program"));
            work.push(v);
            self.visits += v;
        }
        let id = self.defs.len();
        self.defs.push(Definition {
            machine: m,
            prior,
            values,
            work,
        });
        self.seen.insert(k, id);
        id
    }
    fn include(&self, p: Plan, ids: &mut BTreeSet<usize>) {
        for l in p.leaves() {
            ids.insert(l.id);
            ids.extend(self.defs[l.id].prior)
        }
    }
}
#[derive(Default)]
struct Index(BTreeMap<Vec<i64>, Leaf>);
impl Index {
    fn build(bank: &Bank, ids: &BTreeSet<usize>) -> Self {
        let mut out = Self::default();
        for &id in ids {
            let d = &bank.defs[id];
            for (port, [a, b]) in PORTS.into_iter().enumerate() {
                let mut values = Vec::with_capacity(49);
                let mut visits = 0;
                for i in 0..49 {
                    let xy = [i / 7, i % 7];
                    let j = 7 * xy[a] + xy[b];
                    values.push(d.values[j]);
                    visits += d.work[j];
                }
                let leaf = Leaf { id, port, visits };
                let v = out.0.entry(values).or_insert(leaf);
                if visits < v.visits {
                    *v = leaf
                }
            }
        }
        out
    }
    // Solve the second port by exact residual lookup. No all-pairs scan.
    fn solve(&self, target: &[i64], join: bool) -> (Option<Plan>, usize, usize) {
        let mut best = self.0.get(target).map(|&left| Plan {
            left,
            right: None,
            minus: false,
        });
        let mut matches = usize::from(best.is_some());
        let mut probes = 1;
        if join {
            for (k, &left) in &self.0 {
                for minus in [false, true] {
                    let residual: Option<Vec<i64>> = k
                        .iter()
                        .zip(target)
                        .map(|(&a, &t)| {
                            if minus {
                                a.checked_sub(t)
                            } else {
                                t.checked_sub(a)
                            }
                        })
                        .collect();
                    if let Some(r) = residual {
                        probes += 1;
                        if let Some(&right) = self.0.get(&r) {
                            matches += 1;
                            let p = Plan {
                                left,
                                right: Some(right),
                                minus,
                            };
                            if best.is_none_or(|b| p.cost() < b.cost()) {
                                best = Some(p)
                            }
                        }
                    }
                }
            }
        }
        (best, probes, matches)
    }
}
fn head(id: usize) -> Id {
    10000 + id as Id * 10
}
pub(super) fn edge(
    id: Id,
    i: Id,
    target: Id,
    kind: &str,
    props: &[(&str, Value<'_>)],
) -> Result<EdgeDecl> {
    let eid = 4 * id + i;
    Ok(EdgeDecl {
        id: eid,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(kind, eid, props)?,
    })
}
fn emit(ed: &mut Vec<Edit>, bank: &Bank, id: usize) -> Result<()> {
    let d = &bank.defs[id];
    let (p, _, seed) = &d.machine;
    emit_machine(ed, head(id), p, *seed, d.prior.map(head))
}
pub(super) fn emit_machine(
    ed: &mut Vec<Edit>,
    start: Id,
    p: &[Step],
    seed: i64,
    parent: Option<Id>,
) -> Result<()> {
    for (i, s) in p.iter().enumerate() {
        let n = start + i as Id;
        ed.push(Edit::PutNode(
            n,
            Body::new(
                OPS[s.op],
                n,
                &[
                    ("dst", Value::Uint(s.dst as Id)),
                    ("src", Value::Uint(s.src as Id)),
                ],
            )?,
        ));
        let mut row = vec![];
        for b in 0..=usize::from(s.op == 0) {
            row.push(edge(n, b as Id, start + s.next[b] as Id, "successor", &[])?);
        }
        if s.op == 4 {
            row.push(edge(n, 1, parent.ok_or("callee")?, "callee", &[])?);
        }
        ed.push(Edit::SetRow(n, row));
    }
    let n = start + p.len() as Id;
    let mut fields = vec![("fuel", Value::Uint(96))];
    if seed != 0 {
        fields.push(("seed", Value::Int(seed)));
    }
    ed.push(Edit::PutNode(n, Body::new("halt", n, &fields)?));
    Ok(())
}
#[derive(Default)]
struct Trial {
    edits: Vec<Edit>,
    used: BTreeSet<usize>,
    roots: Id,
}
impl Trial {
    fn record(
        &mut self,
        b: &Bank,
        task: usize,
        arm: &str,
        found: (Option<Plan>, usize, usize),
    ) -> Result<J> {
        let (plan, probes, matches) = found;
        let Some(p) = plan else {
            return Ok(json!({"probes":probes,"matches":matches}));
        };
        self.roots += 1;
        let root = self.roots;
        let kind = if p.minus {
            "difference"
        } else if p.right.is_some() {
            "sum"
        } else {
            "single"
        };
        self.edits.push(Edit::PutNode(
            root,
            Body::new(
                kind,
                root,
                &[
                    ("task", Value::Uint(task as Id)),
                    ("arm", Value::Text(arm)),
                    ("left", Value::Uint(p.left.port as Id)),
                    ("right", Value::Uint(p.right.map_or(0, |l| l.port as Id))),
                ],
            )?,
        ));
        let mut row = vec![];
        let mut ids = BTreeSet::new();
        b.include(p, &mut ids);
        let mut parents = BTreeSet::new();
        for (i, l) in p.leaves().enumerate() {
            row.push(edge(root, i as Id, head(l.id), "invoke", &[])?);
            parents.extend(b.defs[l.id].prior);
        }
        self.edits.push(Edit::SetRow(root, row));
        self.used.extend(&ids);
        Ok(
            json!({"root":root,"plan":p,"probes":probes,"matches":matches,"cost":p.cost(),"bodies":ids,"callees":parents,"depth":1+usize::from(p.right.is_some())+usize::from(!parents.is_empty())}),
        )
    }
}
pub(super) fn enumerate(last_equal: bool) -> Search {
    let mut s = space();
    s.last_equal = last_equal;
    for n in 1..=3 {
        for seed in 0..=1 {
            s.seed = seed;
            s.enumerate(n, &mut Search::test);
        }
    }
    s
}
fn study(path: &Path, tasks: Vec<Vec<i64>>) -> Result<J> {
    if path.exists() || !(1..=64).contains(&tasks.len()) || tasks.iter().any(|t| t.len() != 49) {
        return Err("fresh path, 1..64 full grids".into());
    }
    let t = Instant::now();
    let mut bank = Bank::default();
    let mut sets = vec![];
    let mut candidates = BTreeSet::new();
    let mut census = vec![];
    for last in [false, true] {
        let s = enumerate(last);
        let flat: BTreeSet<_> = s
            .groups
            .values()
            .map(|(_, p, seed)| bank.add((p.clone(), 96, *seed), None))
            .collect();
        let helpers: BTreeSet<_> = features(&s)
            .into_iter()
            .map(|m| bank.add(m, None))
            .collect();
        candidates.extend(&helpers);
        census.push(json!({"stats":s.stats,"last":last,"distinct":flat.len(),"helpers":helpers,"bank_audit_cumulative":bank.visits}));
        sets.push((flat, helpers));
    }
    let primitive = t.elapsed().as_micros();
    let (libs, generated) = invention::caller_catalogue();
    let setup = t.elapsed().as_micros();
    let ids: Vec<usize> = candidates.into_iter().collect();
    let mut expanded = BTreeMap::new();
    let mut costs = vec![];
    for chunk in ids.chunks(3) {
        let outputs = std::thread::scope(|scope| {
            let jobs: Vec<_> = chunk
                .iter()
                .map(|&i| {
                    let m = bank.defs[i].machine.clone();
                    let lib = &libs;
                    scope.spawn(move || invention::test_parent(&[], m, lib))
                })
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .collect::<Vec<_>>()
        });
        for (&id, s) in chunk.iter().zip(outputs) {
            let before = bank.visits;
            let result: BTreeSet<_> = s
                .groups
                .values()
                .map(|(_, p, seed)| bank.add((p.clone(), 96, *seed), Some(id)))
                .collect();
            costs.push(
                json!({"id":id,"stats":s.stats,"distinct":result.len(),"audit":bank.visits-before}),
            );
            expanded.insert(id, result);
        }
    }
    let scan = t.elapsed().as_micros();
    sets.push((
        sets[0].0.union(&sets[1].0).copied().collect(),
        ids.iter().copied().collect(),
    ));
    let mut trial = Trial::default();
    let mut modes = vec![];
    for (mode, (flat, parents)) in ["first", "last", "both"].into_iter().zip(sets) {
        let mut full = flat.clone();
        for id in &parents {
            full.extend(&expanded[id]);
        }
        let direct = Index::build(&bank, &flat);
        let all = Index::build(&bank, &full);
        let mut retained = BTreeSet::new();
        let mut steps = vec![];
        for (i, y) in tasks.iter().enumerate() {
            let old = Index::build(&bank, &retained);
            let reuse = old.solve(y, true);
            let primitive = direct.solve(y, false);
            let base = direct.solve(y, true);
            let broad = all.solve(y, true);
            let (stage, selected) = if reuse.0.is_some() {
                ("reuse", reuse)
            } else if base.0.is_some() {
                ("direct", base)
            } else {
                ("expand", broad)
            };
            let mut row = json!({"stage":stage,"available":retained,"reuse_probes":reuse.1});
            for (name, result) in [
                ("primitive", primitive),
                ("direct", base),
                ("expanded", broad),
                ("selected", selected),
            ] {
                row[name] = trial.record(&bank, i, &format!("{mode}_{name}"), result)?;
            }
            if let Some(p) = selected.0 {
                bank.include(p, &mut retained);
            }
            steps.push(row);
        }
        modes.push(json!({"mode":mode,"primitive_ids":flat.len(),"promoted":parents,"expanded_ids":full.len(),"direct_keys":direct.0.len(),"full_keys":all.0.len(),"steps":steps}));
    }
    let lookup = t.elapsed().as_micros();
    let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
    Ok(
        json!({"ok":true,"pin":pin,"modes":modes,"bodies":bodies,"census":census,"caller_generated":generated,"caller_admitted":libs.len(),"expansions":costs,"audit_visits":bank.visits,"us":{"primitive":primitive,"caller_generation":setup-primitive,"expansion":scan-setup,"lookup":lookup-scan,"graph":t.elapsed().as_micros()-lookup}}),
    )
}
fn read(path: &Path, pin: String, root: Id, inputs: Vec<[i64; 2]>, cut: Option<Id>) -> Result<J> {
    if inputs.len() > 4096 {
        return Err("input count".into());
    }
    let f = Repository::open(path, Durability::Device)?;
    let store = f.load(Verify::Now)?;
    let g = reopen(&store, &pin)?;
    let content = hex(g.state());
    evaluate(&g, root, &inputs, cut, &content, true)
}
fn evaluate(
    g: &Graph<'_>,
    root: Id,
    inputs: &[[i64; 2]],
    cut: Option<Id>,
    content: &str,
    strict: bool,
) -> Result<J> {
    let n = g.get(root)?.record;
    if n.label == "binding" || n.label.starts_with("edit_") {
        return edits::read(g, root, inputs, cut, content);
    }
    if n.label == "attach" {
        return adaptive::evaluate_join(g, root, inputs, cut, content);
    }
    let size = match n.label {
        "single" | "derived" => 1,
        "sum" | "difference" => 2,
        "sum3" | "diff3" => 3,
        _ => return Err("unknown root".into()),
    };
    let uses = g.row(root)?;
    let post = match n.get("axis") {
        Some(Value::Uint(axis @ 0..=1)) if size == 3 || n.label == "derived" => {
            let target = uses.uses().get(size).ok_or("transform")?.target;
            Some((
                target,
                axis as usize,
                load_at(g, target.checked_sub(1).ok_or("target")?, 0)?,
            ))
        }
        None | Some(Value::Uint(2)) => None,
        _ => return Err("bad axis".into()),
    };
    if uses.uses().len() != size + usize::from(post.is_some()) {
        return Err("ports".into());
    }
    let mut parts = vec![];
    let mut deps = BTreeSet::new();
    if let Some((id, _, _)) = &post {
        deps.insert(*id);
    }
    for (i, e) in uses.uses().iter().take(size).enumerate() {
        let entry = e.target;
        if entry < 10000 {
            return Err("entry".into());
        }
        let mut callee = 0;
        for j in 0..3 {
            let node = g.get(entry + j)?.record;
            if node.label == "halt" {
                break;
            }
            if node.label == "call" {
                let r = g.row(entry + j)?;
                callee = r.uses().get(1).ok_or("call")?.target;
            }
        }
        let m = load_at(g, entry - 1, callee)?;
        let parent = if callee >= 10000 {
            deps.insert(callee);
            Some(load_at(g, callee - 1, 0)?)
        } else {
            None
        };
        let Some(Value::Uint(k @ 0..=3)) = n.get(["left", "right", "third"][i]) else {
            return Err("port".into());
        };
        parts.push((entry, m, callee, parent, PORTS[k as usize]));
    }
    if strict && cut.is_some_and(|id| !deps.contains(&id)) {
        return Err("unknown callee".into());
    }
    let mut rows = vec![];
    for point in inputs {
        let mut answer = None;
        let mut work = 0;
        let mut calls = vec![];
        for (i, (entry, m, callee, parent, [a, b])) in parts.iter().enumerate() {
            let mut trace = vec![];
            let (v, w) = run(
                &m.0,
                if cut == Some(*callee) {
                    None
                } else {
                    parent.as_ref()
                },
                m.2,
                [point[*a], point[*b]],
                m.1,
                None,
                Some(&mut trace),
            );
            work += w;
            for event in trace.into_iter().filter(J::is_object) {
                calls.push(json!([i, entry, callee, event]));
            }
            let v = if let (true, Some((id, axis, m)), Some(u)) = (i + 1 == size, &post, v) {
                let args = [point[*axis], u];
                let (z, w) = if cut == Some(*id) {
                    (None, 0)
                } else {
                    run(&m.0, None, m.2, args, m.1, None, None)
                };
                work += w;
                calls.push(json!([i,root,id,{"args":args,"answer":z,"visits":w}]));
                z
            } else {
                v
            };
            if i == 0 {
                answer = v;
            } else {
                work += 1;
                answer = answer.zip(v).and_then(|(a, b)| {
                    if i == 2 || matches!(n.label, "sum" | "sum3") {
                        a.checked_add(b)
                    } else {
                        a.checked_sub(b)
                    }
                });
            }
            if answer.is_none() {
                break;
            }
        }
        rows.push(json!([answer, work, calls]));
    }
    Ok(json!({"ok":true,"answers":rows,"content":content,"dependencies":deps}))
}
pub(super) fn process(path: &Path, q: Query) -> Result<J> {
    match q {
        Query::Editfit {
            tasks,
            sets,
            promote,
            share,
            feedback,
        } => edits::fit(path, tasks, sets, promote, share, feedback),
        Query::Capture { pin, root } => edits::capture(path, pin, root),
        Query::Specialise {
            pin,
            root,
            answers,
            prior,
        } => edits::revise(path, pin, root, answers, prior),
        Query::Adaptive {
            tasks,
            strategy,
            budget,
        } => adaptive::fit(path, tasks, strategy, budget),
        Query::Offspring {
            pin,
            root,
            enabled,
            limit,
            shuffle,
            tasks,
        } => lifetime::offspring(path, pin, root, enabled, limit, tasks, shuffle),
        Query::Lifetime {
            tasks,
            probes,
            strategy,
        } => lifetime::study(path, tasks, probes, strategy),
        Query::Online { tasks, promote } => online(path, tasks, promote),
        Query::Study { tasks } => study(path, tasks),
        Query::Read {
            pin,
            root,
            inputs,
            cut,
        } => read(path, pin, root, inputs, cut),
    }
}

fn publish(
    path: &Path,
    tasks: &[Vec<i64>],
    bank: &Bank,
    mut trial: Trial,
) -> Result<(String, Vec<J>)> {
    for (i, task) in tasks.iter().enumerate() {
        for (j, &answer) in task.iter().enumerate() {
            let id = 1000 + (i * 49 + j) as Id;
            trial.edits.push(Edit::PutNode(
                id,
                Body::new(
                    "example",
                    id,
                    &[
                        ("task", Value::Uint(i as Id)),
                        ("x", Value::Uint((j / 7) as Id)),
                        ("y", Value::Uint((j % 7) as Id)),
                        ("answer", Value::Int(answer)),
                    ],
                )?,
            ));
        }
    }
    let mut bodies = vec![];
    for &id in &trial.used {
        emit(&mut trial.edits, bank, id)?;
        let d = &bank.defs[id];
        bodies.push(json!({"id":id,"head":head(id),"prior":d.prior,"machine":d.machine}));
    }
    let mut store = Store::new();
    let c = commit(&store, &[], &trial.edits)?;
    let pin = hex(c.clone().admit(&mut store)?);
    let mut f = Repository::create(path, Durability::Device)?;
    f.publish("hierarchy", &c, &[])?;

    Ok((pin, bodies))
}

// A separate run pays for every catalogue it opens. No test cases or
// precomputed expansion results from the exhaustive controls are imported.
fn online(path: &Path, tasks: Vec<Vec<i64>>, promote: bool) -> Result<J> {
    if path.exists() || !(1..=64).contains(&tasks.len()) || tasks.iter().any(|t| t.len() != 49) {
        return Err("fresh path, 1..64 grids".into());
    }
    let t = Instant::now();
    let s = enumerate(false);
    let mut bank = Bank::default();
    let mut active: BTreeSet<_> = s
        .groups
        .values()
        .map(|(_, p, seed)| bank.add((p.clone(), 96, *seed), None))
        .collect();
    let helpers: BTreeSet<_> = features(&s)
        .into_iter()
        .map(|m| bank.add(m, None))
        .collect();
    let mut catalogue = None;
    let mut retained = BTreeSet::new();
    let mut scanned = BTreeSet::new();
    let mut index = Index::build(&bank, &active);
    let mut trial = Trial::default();
    let mut steps = vec![];
    let initial = t.elapsed().as_micros();
    let mut visits = s.stats.visits;
    let mut candidates = s.stats.candidates;
    for (i, target) in tasks.iter().enumerate() {
        let old = retained.clone();
        let mut probes = 0;
        let mut attempts = vec![];
        let mut stage = "cached";
        let mut result = if promote {
            Index::build(&bank, &old).solve(target, true)
        } else {
            (None, 0, 0)
        };
        probes += result.1;
        if result.0.is_some() {
            stage = "reuse"
        } else {
            result = index.solve(target, true);
            probes += result.1;
        }
        if result.0.is_none() {
            stage = "expand";
            let mut todo: Vec<_> = helpers.difference(&scanned).copied().collect();
            if promote {
                todo.sort_by_key(|i| !old.contains(i));
            }
            for id in todo {
                let (lib, _) = catalogue.get_or_insert_with(invention::caller_catalogue);
                let b = invention::test_parent(&[], bank.defs[id].machine.clone(), lib);
                scanned.insert(id);
                visits += b.stats.visits;
                candidates += b.stats.candidates;
                for (_, p, seed) in b.groups.values() {
                    active.insert(bank.add((p.clone(), 96, *seed), Some(id)));
                }
                index = Index::build(&bank, &active);
                result = index.solve(target, true);
                probes += result.1;
                attempts.push(
                    json!({"parent":id,"stats":b.stats,"probes":result.1,"keys":index.0.len()}),
                );
                if result.0.is_some() {
                    break;
                }
            }
        }
        if let Some(plan) = result.0 {
            bank.include(plan, &mut retained);
        }
        let choice = trial.record(&bank, i, "online", result)?;
        steps.push(json!({"selected":choice,"available":old,"stage":stage,"attempts":attempts,"probes":probes,"cumulative_candidates":candidates,"cumulative_visits":visits+bank.visits,"elapsed_us":t.elapsed().as_micros()}));
    }
    let lookup = t.elapsed().as_micros();
    let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
    Ok(
        json!({"ok":true,"pin":pin,"bodies":bodies,"promote":promote,"modes":[{"mode":"online","steps":steps}],"primitive":s.stats,"caller_generated":catalogue.as_ref().map_or(0,|c|c.1),"us":{"initial":initial,"search":lookup-initial,"graph":t.elapsed().as_micros()-lookup}}),
    )
}
