//! Compile reachable operands from the pinned native graph. Cache only per read.
use super::*;

struct BodyOp {
    op: Op,
    inputs: Vec<Id>,
    recur: bool,
    operator: Option<Id>,
    callee: Option<Id>,
}
#[derive(Default)]
struct Native {
    bank: Bank,
    code: BTreeMap<Id, BodyOp>,
    deps: BTreeSet<Id>,
}
impl Native {
    fn install(&mut self, m: Machine, prior: Option<usize>) -> usize {
        let i = self.bank.defs.len();
        self.bank.defs.push(Definition {
            machine: m,
            prior,
            values: vec![],
            work: vec![],
        });
        i
    }
    fn load(&mut self, g: &Graph<'_>, id: Id, depth: usize) -> Result<()> {
        if depth > 128 {
            return Err("operand cycle or depth".into());
        }
        if self.code.contains_key(&id) {
            return Ok(());
        }
        let n = g.get(id)?.record;
        let row = g.row(id)?;
        let mut inputs = vec![];
        let mut operator = None;
        let mut callee = None;
        let mut recur = false;
        for u in row.uses() {
            match u.record.label {
                "operand" => {
                    self.load(g, u.target, depth + 1)?;
                    inputs.push(u.target);
                }
                "operator" => operator = Some(u.target),
                "feedback" if u.target == id => recur = true,
                _ => return Err("edit edge".into()),
            }
        }
        let op = match n.label {
            "edit_x" => Op::X,
            "edit_y" => Op::Y,
            "edit_add" => Op::Plus,
            "edit_sub" => Op::Minus,
            "edit_branch" => Op::Gate,
            "edit_union" => Op::Union,
            "edit_except" => Op::Except,
            "edit_meet" => Op::Meet,
            "edit_move" => Op::Move,
            "edit_call" => {
                let h = operator.ok_or("operator")?;
                self.deps.insert(h);
                for k in h..h + 3 {
                    match g.get(k)?.record.label {
                        "halt" => break,
                        "call" => {
                            callee = Some(g.row(k)?.uses().get(1).ok_or("callee")?.target);
                        }
                        _ => (),
                    }
                }
                let parent = if let Some(c) = callee {
                    self.deps.insert(c);
                    Some(self.install(load_at(g, c - 1, 0)?, None))
                } else {
                    None
                };
                Op::Machine(self.install(load_at(g, h - 1, callee.unwrap_or(0))?, parent))
            }
            _ => return Err("operator".into()),
        };
        if inputs.len() != if matches!(op, Op::X | Op::Y) { 0 } else { 2 } {
            return Err("edit arity".into());
        }
        self.deps.insert(id);
        self.code.insert(
            id,
            BodyOp {
                op,
                inputs,
                recur,
                operator,
                callee,
            },
        );
        Ok(())
    }
    fn run(
        &self,
        id: Id,
        env: [i64; 2],
        cut: Option<Id>,
        memo: &mut BTreeMap<Id, Option<i64>>,
        events: &mut Vec<J>,
    ) -> (Option<i64>, usize) {
        if let Some(v) = memo.get(&id) {
            events.push(json!({"id":id,"reuse":true,"value":v}));
            return (*v, 1);
        }
        let n = &self.code[&id];
        let mut args = env;
        let mut work = 0;
        let mut complete = true;
        for (i, &operand) in n.inputs.iter().enumerate() {
            let (v, w) = self.run(operand, env, cut, memo, events);
            work += w;
            if let Some(z) = v {
                args[i] = z;
            } else {
                complete = false;
            }
        }
        let (v, w) = if !complete || cut == Some(id) || cut.is_some() && cut == n.operator {
            (None, 0)
        } else if cut.is_some() && cut == n.callee {
            let Op::Machine(i) = n.op else { unreachable!() };
            let (p, fuel, seed) = &self.bank.defs[i].machine;
            let (z, w) = run(p, None, *seed, args, *fuel, None, None);
            (z, w + 1)
        } else {
            n.op.apply(&self.bank, args, n.recur)
        };
        memo.insert(id, v);
        events.push(json!({"id":id,"ordered":n.inputs,"value":v,"operator":n.operator,"feedback":n.recur,"local":w}));
        (v, work + w)
    }
}

pub(in super::super) fn read(
    g: &Graph<'_>,
    root: Id,
    inputs: &[[i64; 2]],
    cut: Option<Id>,
    content: &str,
) -> Result<J> {
    let body = if g.get(root)?.record.label == "binding" {
        g.row(root)?.uses().first().ok_or("body")?.target
    } else {
        root
    };
    let mut native = Native::default();
    native.load(g, body, 0)?;
    if cut.is_some_and(|id| !native.deps.contains(&id)) {
        return Err("unknown cut".into());
    }
    let mut answers = vec![];
    for &xy in inputs {
        let mut trace = vec![];
        let (v, work) = native.run(body, xy, cut, &mut BTreeMap::new(), &mut trace);
        answers.push(json!([v, work, trace]));
    }
    Ok(
        json!({"ok":true,"body":body,"content":content,"answers":answers,"dependencies":native.deps}),
    )
}

// Qualification-only revision, deliberately restricted to the set transfer.
pub(in super::super) fn revise(
    path: &Path,
    pin: String,
    root: Id,
    answers: Vec<i64>,
    prior: Option<recipe::Prior>,
) -> Result<J> {
    if answers.len() != 49 {
        return Err("grid".into());
    }
    let mut repo = Repository::open(path, Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let g = reopen(&store, &pin)?;
    let parent = g.commit();
    if repo.head("hierarchy")? != Some(parent) {
        return Err("stale revision".into());
    }
    let nodes = g.nodes()?;
    let bindings = nodes
        .iter()
        .filter(|n| n.record.label == "binding")
        .map(|n| n.id)
        .collect::<Vec<_>>();
    if !bindings.contains(&root) || nodes.iter().any(|n| n.record.label == "edit_call") {
        return Err("set binding required".into());
    }
    let field = |id| match g.get(id)?.record.get("task") {
        Some(Value::Uint(i)) => Result::<Id>::Ok(i),
        _ => Err("task".into()),
    };
    let task = field(root)?;
    let fresh = nodes.iter().map(|n| n.id).max().unwrap() + 1;
    let use_edge = g.row(root)?.uses()[0].declaration();
    let body = use_edge.target;
    let before = g.get(body)?.record.label;
    let row = g
        .row(body)?
        .uses()
        .iter()
        .map(|u| u.declaration())
        .collect::<Vec<_>>();
    let mut proposals = vec![];
    let mut others = BTreeSet::new();
    for &id in &bindings {
        let other = g.row(id)?.uses()[0].target;
        if other != body && others.insert(other) {
            let mut e = use_edge.clone();
            e.target = other;
            proposals.push((
                "share",
                other,
                g.get(other)?.record.label.to_string(),
                vec![Edit::ReplaceEdge(e)],
            ));
        }
    }
    if row.len() >= 2 {
        for local in [false, true] {
            let to = if local { fresh } else { body };
            for op in [Op::Gate, Op::Union, Op::Except, Op::Meet, Op::Move] {
                for swap in [false, true] {
                    if op.name() == before && !swap {
                        continue;
                    }
                    let mut change = vec![Edit::PutNode(to, Body::new(op.name(), to, &[])?)];
                    let mut links = vec![];
                    for k in 0..2 {
                        let src = if swap { 1 - k } else { k };
                        links.push(edge(to, k as Id, row[src].target, "operand", &[])?);
                    }
                    if row.len() == 3 {
                        links.push(edge(to, 2, to, "feedback", &[])?);
                    }
                    change.push(Edit::SetRow(to, links));
                    if local {
                        let mut e = use_edge.clone();
                        e.target = to;
                        change.push(Edit::ReplaceEdge(e));
                    }
                    proposals.push((
                        if local {
                            "duplicate_redirect"
                        } else {
                            "substitute"
                        },
                        to,
                        op.name().to_string(),
                        change,
                    ));
                }
            }
        }
    }
    if let Some(prior) = prior {
        let suggestion = recipe::apply(prior, &g, root, fresh)?;
        // Move an equivalent proposal to the front. Never test it twice.
        proposals.retain(|(_, _, _, edits)| edits != &suggestion.3);
        proposals.insert(0, suggestion);
    }
    let mut expected = vec![];
    for &id in &bindings {
        let k = field(id)?;
        let mut y = vec![];
        for j in 0..49 {
            let Some(Value::Int(t)) = g.get(1000 + 49 * k + j)?.record.get("answer") else {
                return Err("evidence".into());
            };
            y.push(t);
        }
        if id == root {
            if y == answers {
                return Err("unchanged lesson".into());
            }
            y.clone_from(&answers);
        }
        expected.push(y);
    }
    let mut trials = vec![];
    let mut selected = None;
    let mut visits = 0usize;
    for (route, to, op, mut edits) in proposals {
        for (j, &answer) in answers.iter().enumerate() {
            let id = 1000 + task * 49 + j as Id;
            edits.push(Edit::PutNode(
                id,
                Body::new(
                    "example",
                    id,
                    &[
                        ("task", Value::Uint(task)),
                        ("x", Value::Uint((j / 7) as Id)),
                        ("y", Value::Uint((j % 7) as Id)),
                        ("answer", Value::Int(answer)),
                    ],
                )?,
            ));
        }
        let c = commit(&store, &[parent], &edits)?;
        let new = c.clone().admit(&mut store)?;
        let tx = reopen(&store, &hex(new))?;
        let mut changed = 0;
        let mut damage = 0;
        for (&id, y) in bindings.iter().zip(&expected) {
            let out = read(&tx, id, &grid(), None, "")?;
            for (event, &goal) in out["answers"].as_array().unwrap().iter().zip(y) {
                visits += event[1].as_u64().unwrap() as usize;
                if event[0].as_i64() != Some(goal) {
                    if id == root {
                        changed += 1
                    } else {
                        damage += 1
                    }
                }
            }
        }
        trials.push(json!({"route":route,"body":to,"kind":op,"target_errors":changed,"sibling_errors":damage}));
        if changed == 0 && damage == 0 {
            repo.publish("hierarchy", &c, &[])?;
            selected =
                Some(json!({"route":route,"body":to,"pin":hex(new),"content":hex(tx.state())}));
            break;
        }
    }
    Ok(
        json!({"ok":true,"selected":selected,"parent":pin,"root":root,"original":body,"trials":trials,"visits":visits}),
    )
}
