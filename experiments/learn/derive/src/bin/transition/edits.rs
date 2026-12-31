//! INVENT-008. Bounded connection search. No predefined polynomial shapes.
use super::*;
#[path = "recipe.rs"]
mod recipe;
#[path = "edits_store.rs"]
mod store;
pub(super) use recipe::{capture, Prior};
pub(super) use store::{read, revise};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
enum Op {
    X,
    Y,
    Plus,
    Minus,
    Gate,
    Union,
    Except,
    Meet,
    Move,
    Machine(usize),
}
impl Op {
    fn name(self) -> &'static str {
        match self {
            Self::X => "edit_x",
            Self::Y => "edit_y",
            Self::Plus => "edit_add",
            Self::Minus => "edit_sub",
            Self::Union => "edit_union",
            Self::Except => "edit_except",
            Self::Meet => "edit_meet",
            Self::Gate => "edit_branch",
            Self::Move => "edit_move",
            Self::Machine(_) => "edit_call",
        }
    }
    // Same evaluator for signature construction and cold graph execution.
    fn apply(self, bank: &Bank, [a, b]: [i64; 2], recur: bool) -> (Option<i64>, usize) {
        let mut state = a;
        let mut work = 0;
        for _ in 0..8 {
            work += 1;
            let next = match self {
                Self::X => Some(a),
                Self::Y => Some(b),
                Self::Plus => state.checked_add(b),
                Self::Minus => state.checked_sub(b),
                Self::Gate => Some(if state != 0 { b } else { 0 }),
                Self::Union => Some(state | b),
                Self::Except => Some(state & !b),
                Self::Meet => Some(state & b),
                Self::Move => Some((state | (state << 1)) & b & 255),
                Self::Machine(i) => {
                    let d = &bank.defs[i];
                    let (p, fuel, seed) = &d.machine;
                    let (z, w) = run(
                        p,
                        d.prior.map(|j| &bank.defs[j].machine),
                        *seed,
                        [state, b],
                        *fuel,
                        None,
                        None,
                    );
                    work += w;
                    z
                }
            };
            if !recur || next.is_none() || next == Some(state) {
                return (next, work);
            }
            state = next.unwrap();
        }
        (None, work)
    }
}
type Sig = [i64; 49];
#[derive(Clone)]
struct ArcOp {
    op: Op,
    inputs: [usize; 2],
    recur: bool,
    values: Sig,
    local: usize,
}
#[derive(Default, Serialize)]
struct Work {
    tried: usize,
    visits: usize,
    partial: usize,
    duplicate: usize,
    probes: usize,
    offered: usize,
}
struct Space<'a> {
    bank: &'a Bank,
    nodes: Vec<ArcOp>,
    seen: BTreeMap<Sig, usize>,
    work: Work,
    target: Sig,
    hits: Vec<usize>,
}
impl<'a> Space<'a> {
    fn new(bank: &'a Bank, target: Sig) -> Self {
        let mut space = Self {
            bank,
            nodes: vec![],
            seen: BTreeMap::new(),
            work: Work::default(),
            target,
            hits: vec![],
        };
        space.offer(Op::X, [0, 0], false);
        space.offer(Op::Y, [0, 0], false);
        space
    }
    fn offer(&mut self, op: Op, inputs: [usize; 2], recur: bool) -> Option<usize> {
        self.work.tried += 1;
        let mut values = [0; 49];
        let mut local = 0;
        for (j, v) in values.iter_mut().enumerate() {
            let xy = match op {
                Op::X | Op::Y => [(j / 7) as i64, (j % 7) as i64],
                _ => inputs.map(|i| self.nodes[i].values[j]),
            };
            let (z, w) = op.apply(self.bank, xy, recur);
            self.work.visits += w;
            local += w;
            let Some(n) = z else {
                self.work.partial += 1;
                return None;
            };
            *v = n;
        }
        if values != self.target {
            if let Some(id) = self.seen.get(&values) {
                self.work.duplicate += 1;
                return Some(*id);
            }
        }
        let id = self.nodes.len();
        self.nodes.push(ArcOp {
            op,
            inputs,
            recur,
            values,
            local,
        });
        self.seen.entry(values).or_insert(id);
        if values == self.target {
            self.hits.push(id);
        }
        Some(id)
    }
    fn cost(&self, id: usize, seen: &mut BTreeSet<usize>, share: bool) -> usize {
        let n = &self.nodes[id];
        if share && !seen.insert(id) {
            return 49;
        }
        n.local
            + if matches!(n.op, Op::X | Op::Y) {
                0
            } else {
                n.inputs.iter().map(|i| self.cost(*i, seen, share)).sum()
            }
    }
    fn solve(&mut self, ops: &[Op], sets: bool, feedback: bool) {
        let seeds = self.nodes.len();
        // Uniform connect and redirect trials. Optionally allow feedback at each primitive.
        let cap = 40000;
        'layer: for l in 0..seeds {
            for r in 0..seeds {
                for &op in ops {
                    self.offer(op, [l, r], false);
                    if feedback {
                        self.offer(op, [l, r], true);
                    }
                    if self.work.tried >= cap {
                        break 'layer;
                    }
                }
            }
        }
        let next = self.nodes.len();
        // New nodes may feed both ports or either side of an external port.
        'layer: for i in seeds..next {
            for args in [[i, i], [0, i], [1, i], [i, 0], [i, 1]] {
                for &op in ops {
                    if self.work.tried >= cap {
                        break 'layer;
                    }
                    self.offer(op, args, false);
                }
            }
        }
        if sets {
            let end = self.nodes.len();
            'scan: for a in 0..end {
                for b in 0..end {
                    for &op in ops {
                        if self.work.tried >= cap {
                            break 'scan;
                        }
                        self.offer(op, [a, b], false);
                    }
                }
            }
        } else {
            // Accelerate the last two invertible primitive joins only.
            for a in 0..self.nodes.len() {
                for op in [Op::Plus, Op::Minus] {
                    let mut sig = [0; 49];
                    let mut ok = true;
                    for (i, z) in sig.iter_mut().enumerate() {
                        let x = self.nodes[a].values[i];
                        let y = self.target[i];
                        let Some(v) = (if op == Op::Plus {
                            y.checked_sub(x)
                        } else {
                            x.checked_sub(y)
                        }) else {
                            ok = false;
                            break;
                        };
                        *z = v;
                    }
                    if ok {
                        self.work.probes += 1;
                        if let Some(&b) = self.seen.get(&sig) {
                            self.offer(op, [a, b], false);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct Archive {
    installed: BTreeMap<String, Id>, // syntactic identity only
    nodes: Vec<(Op, [Id; 2], bool, Id)>,
    next: Id,
}
impl Archive {
    fn mount(&self, space: &mut Space<'_>) {
        let mut map = BTreeMap::new();
        for &(op, xy, recur, id) in &self.nodes {
            let args = if matches!(op, Op::X | Op::Y) {
                [0, 0]
            } else {
                xy.map(|j| map[&j])
            };
            if let Some(k) = space.offer(op, args, recur) {
                map.insert(id, k);
            }
        }
        space.work.offered = self.nodes.len();
    }
    fn emit(
        &mut self,
        s: &Space<'_>,
        i: usize,
        trial: &mut Trial,
        share: bool,
        log: &mut Vec<J>,
    ) -> Result<Id> {
        let n = &s.nodes[i];
        let mut args = [0; 2];
        if !matches!(n.op, Op::X | Op::Y) {
            for (j, a) in n.inputs.iter().enumerate() {
                args[j] = self.emit(s, *a, trial, share, log)?
            }
        }
        let key = format!("{:?}/{args:?}/{}", n.op, n.recur);
        if share {
            if let Some(&id) = self.installed.get(&key) {
                log.push(json!({"op":"share","id":id}));
                return Ok(id);
            }
        }
        self.next += 1;
        let id = 1_000_000 + self.next;
        let mut refs = vec![];
        if args[0] != 0 {
            for (j, &a) in args.iter().enumerate() {
                refs.push(edge(id, j as Id, a, "operand", &[])?)
            }
        }
        if let Op::Machine(k) = n.op {
            trial.used.insert(k);
            trial.used.extend(s.bank.defs[k].prior);
            refs.push(edge(id, 2, head(k), "operator", &[])?);
        }
        if n.recur {
            refs.push(edge(id, refs.len() as Id, id, "feedback", &[])?);
        }
        trial
            .edits
            .push(Edit::PutNode(id, Body::new(n.op.name(), id, &[])?));
        trial.edits.push(Edit::SetRow(id, refs));
        log.push(json!({"op":"create","id":id,"kind":n.op,"connect":args,"recur":n.recur}));
        self.installed.insert(key, id);
        self.nodes.push((n.op, args, n.recur, id));
        Ok(id)
    }
}

pub(super) fn fit(
    path: &Path,
    tasks: Vec<Vec<i64>>,
    sets: bool,
    promote: bool,
    share: bool,
    feedback: bool,
) -> Result<J> {
    if path.exists() || tasks.is_empty() || tasks.len() > 32 || tasks.iter().any(|t| t.len() != 49)
    {
        return Err("fresh path, 1..32 full grids".into());
    }
    let started = Instant::now();
    let mut bank = Bank::default();
    let mut trial = Trial::default();
    let mut active = BTreeSet::new();
    let mut todo = vec![];
    let mut original = 0usize;
    let mut candidates = 0usize;
    if !sets {
        let s = enumerate(false);
        original += s.stats.visits;
        candidates += s.stats.candidates;
        for (_, p, seed) in s.groups.values() {
            active.insert(bank.add((p.clone(), 96, *seed), None));
        }
        todo.extend(features(&s).into_iter().map(|m| bank.add(m, None)));
    }
    let mut index = Index::build(&bank, &active);
    let mut passes = 0;
    let mut retained = BTreeSet::new();
    let mut archive = Archive::default();
    let mut steps = vec![];
    let mut charged = 0;
    for (task, target) in tasks.iter().enumerate() {
        let mut sel = index.solve(target, true);
        let mut probes = sel.1;
        let mut acquired = J::Null;
        if sel.0.is_none() && !todo.is_empty() && passes == 0 {
            todo.sort_by_key(|k| !retained.contains(k));
            let parent = todo.remove(0);
            let (lib, _) = invention::caller_catalogue();
            let exp = invention::test_parent(&[], bank.defs[parent].machine.clone(), &lib);
            passes += 1;
            original += exp.stats.visits;
            candidates += exp.stats.candidates;
            acquired = json!({"parent":parent,"stats":exp.stats});
            for (_, p, seed) in exp.groups.values() {
                active.insert(bank.add((p.clone(), 96, *seed), Some(parent)));
            }
            index = Index::build(&bank, &active);
            sel = index.solve(target, true);
            probes += sel.1;
        }
        if let Some(p) = sel.0 {
            bank.include(p, &mut retained);
            let selected = trial.record(&bank, task, "original", sel)?;
            steps.push(
                json!({"selected":selected,"route":"base","probes":probes,"catalogue":acquired}),
            );
            continue;
        }
        let mut s = Space::new(&bank, target.as_slice().try_into()?);
        let mut ops = if sets {
            vec![Op::Gate, Op::Union, Op::Except, Op::Meet, Op::Move]
        } else {
            vec![Op::Plus, Op::Minus, Op::Gate]
        };
        if promote {
            archive.mount(&mut s);
        }
        for &id in &retained {
            let op = Op::Machine(id);
            for xy in PORTS {
                s.offer(op, xy, false);
            }
            ops.push(op);
        }
        let prior = s.hits.len();
        if prior == 0 {
            s.solve(&ops, sets, feedback)
        }
        charged += s.work.visits;
        let mut selected = J::Null;
        let mut log = vec![];
        if let Some((cost, i)) = s
            .hits
            .iter()
            .map(|&k| (s.cost(k, &mut BTreeSet::new(), share), k))
            .min()
        {
            let body = archive.emit(&s, i, &mut trial, share, &mut log)?;
            trial.roots += 1;
            let root = trial.roots;
            trial.edits.push(Edit::PutNode(
                root,
                Body::new("binding", root, &[("task", Value::Uint(task as Id))])?,
            ));
            trial
                .edits
                .push(Edit::SetRow(root, vec![edge(root, 0, body, "use", &[])?]));
            selected = json!({"root":root,"body":body,"cost":cost});
        }
        steps.push(json!({"route":"edits","selected":selected,"catalogue":acquired,"prior_matches":prior,"matches":s.hits.len(),"visits":s.work.visits,"probes":probes+s.work.probes,"unique":s.seen.len(),"work":s.work,"edits":log,"operators":ops}));
    }
    let (pin, bodies) = publish(path, &tasks, &bank, trial)?;
    Ok(
        json!({"ok":true,"pin":pin,"steps":steps,"bodies":bodies,"sets":sets,"feedback":feedback,"promote":promote,"share":share,
         "base_visits":original+bank.visits,"base_attempts":candidates,"visits":original+bank.visits+charged,"edit_visits":charged,"us":started.elapsed().as_micros()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feedback_uses_declared_bound_and_refuses_cycles() {
        let b = Bank::default();
        assert_eq!(Op::Move.apply(&b, [1, 255], false), (Some(3), 1));
        assert_eq!(Op::Move.apply(&b, [1, 255], true), (Some(255), 8));
        assert_eq!(Op::Plus.apply(&b, [0, 1], true), (None, 8));
        assert_eq!(Op::Plus.apply(&b, [i64::MAX, 1], false), (None, 1));
    }
    #[test]
    fn branch_direction_matters_even_with_equal_inputs_in_training() {
        let b = Bank::default();
        assert_eq!(Op::Gate.apply(&b, [3, 3], false).0, Some(3));
        assert_eq!(Op::Gate.apply(&b, [1, 3], false).0, Some(3));
        assert_eq!(Op::Gate.apply(&b, [3, 1], false).0, Some(1));
        assert_eq!(Op::Gate.apply(&b, [0, 3], false).0, Some(0));
    }
}
