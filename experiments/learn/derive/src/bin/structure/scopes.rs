use super::*;
use grammar::{Frame, Law, Rules};

fn rules(g: &Graph<'_>) -> Result<Rules> {
    let mut rules = BTreeMap::new();
    for n in g.nodes()? {
        if n.record.label == "decision" {
            rules.insert(
                train::cue(n.record)?.to_owned(),
                (n.id, train::choice(n.record)?),
            );
        }
    }
    Ok(rules)
}
fn text<'a>(r: Record<'a>, key: &str) -> Result<&'a str> {
    if let Some(Value::Text(s)) = r.get(key) {
        Ok(s)
    } else {
        Err("missing text".into())
    }
}
fn example(r: Record<'_>) -> Result<Lesson> {
    let mut expr = vec![];
    for i in 0..9 {
        match r.get(&format!("slot{i}")) {
            Some(Value::Int(v)) => expr.push(json!(v)),
            Some(Value::Text(s)) => expr.push(json!(s)),
            None => break,
            _ => return Err("invalid expression".into()),
        }
    }
    let Some(Value::Int(y)) = r.get("target") else {
        return Err("missing target".into());
    };
    Ok((text(r, "context")?.to_owned(), expr, y))
}
fn example_edits(id: Id, lesson: &Lesson, rules: &Rules) -> Result<[Edit; 2]> {
    let (context, expr, y) = lesson;
    let names = (0..expr.len())
        .map(|i| format!("slot{i}"))
        .collect::<Vec<_>>();
    let mut props = vec![
        ("context", Value::Text(context)),
        ("target", Value::Int(*y)),
    ];
    let mut inputs = vec![];
    for (i, v) in expr.iter().enumerate() {
        let value = if let Some(s) = v.as_str() {
            let def = rules
                .get(s)
                .ok_or("compound needs single-operation lessons for every cue")?
                .0;
            inputs.push(edge(2 * LINKS + 8 * (id - EXAMPLES) + i as Id, def)?);
            Value::Text(s)
        } else {
            Value::Int(v.as_i64().ok_or("expected number")?)
        };
        props.push((&names[i], value));
    }
    Ok([
        Edit::PutNode(id, Body::new("example", id, &props)?),
        Edit::SetRow(id, inputs),
    ])
}
struct Scope {
    id: Id,
    context: Option<String>,
    support: Vec<Id>,
    scores: Vec<u64>,
}
impl Scope {
    fn new(id: Id, context: Option<String>, n: usize) -> Self {
        Self {
            id,
            context,
            support: vec![],
            scores: vec![0; n],
        }
    }
    fn winners(&self) -> Vec<usize> {
        self.scores
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == self.support.len() as u64)
            .map(|(i, _)| i)
            .collect()
    }
    fn edits(&self) -> Result<[Edit; 2]> {
        let names = (0..self.scores.len())
            .map(|i| format!("score{i:03}"))
            .collect::<Vec<_>>();
        let mut props = vec![];
        if let Some(name) = &self.context {
            props.push(("context", Value::Text(name.as_str())));
        }
        for (name, &s) in names.iter().zip(&self.scores) {
            props.push((name.as_str(), Value::Uint(s)));
        }
        let edges = self
            .support
            .iter()
            .map(|&id| {
                edge(
                    LINKS + 2 * (id - EXAMPLES) + u64::from(self.context.is_some()),
                    id,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        Ok([
            Edit::PutNode(self.id, Body::new("scope", self.id, &props)?),
            Edit::SetRow(self.id, edges),
        ])
    }
}

pub fn fit(g: &Graph<'_>, mut extra: Vec<Lesson>) -> Result<Vec<Edit>> {
    let rules = rules(g)?;
    let laws = grammar::laws();
    let ids = (0..laws.len()).collect::<Vec<_>>();
    let mut edits = vec![];
    let mut scopes = BTreeMap::new();
    scopes.insert(None, Scope::new(POOL, None, laws.len()));
    let mut examples = g
        .nodes()?
        .into_iter()
        .filter(|n| n.record.label == "example")
        .map(|n| example(n.record))
        .collect::<Result<Vec<_>>>()?;
    let old = examples.len();
    examples.append(&mut extra);
    for (i, lesson) in examples.iter().enumerate() {
        let id = EXAMPLES + i as Id;
        let (context, expr, target) = lesson;
        let frame = Frame::resolve(expr, &rules)?
            .ok_or("compound needs resolved single-operation bindings")?;
        if i >= old {
            edits.extend(example_edits(id, lesson, &rules)?);
        }
        let mut matching = vec![];
        // All laws that give the same ordered graph share one Core evaluation.
        for (tree, group) in frame.alternatives(&laws, &ids) {
            let row = frame.execute(&tree, g.commit(), context, POOL, None)?;
            if row["value"].as_i64() == Some(*target) {
                matching.extend(group);
            }
        }
        for key in [None, Some(context.clone())] {
            let scope = scopes
                .entry(key.clone())
                .or_insert_with(|| Scope::new(POOL + 1 + i as Id, key, laws.len()));
            scope.support.push(id);
            for &k in &matching {
                scope.scores[k] += 1;
            }
        }
    }
    for scope in scopes.values() {
        edits.extend(scope.edits()?);
    }
    Ok(edits)
}

struct Model {
    laws: Vec<Law>,
    rules: Rules,
    scopes: BTreeMap<Option<String>, Scope>,
    mode: Mode,
    split: bool,
}
impl Model {
    fn load(g: &Graph<'_>) -> Result<Self> {
        let laws = grammar::laws();
        let mode = Mode::read(g)?;
        let mut scopes = BTreeMap::new();
        for n in g.nodes()? {
            if n.record.label != "scope" {
                continue;
            }
            let key = if n.id == POOL {
                None
            } else {
                Some(text(n.record, "context")?.to_owned())
            };
            let mut s = Scope::new(n.id, key.clone(), laws.len());
            for (i, v) in s.scores.iter_mut().enumerate() {
                let Some(Value::Uint(exact)) = n.record.get(&format!("score{i:03}")) else {
                    return Err("missing score".into());
                };
                *v = exact;
            }
            s.support = g.row(n.id)?.uses().iter().map(|e| e.target).collect();
            scopes.insert(key, s);
        }
        let pooled = scopes.get(&None).ok_or("missing pooled scope")?;
        let split = match mode {
            Mode::Pooled => false,
            Mode::Separate => true,
            Mode::Auto => scopes.len() >= 3 && pooled.winners().is_empty(),
        };
        Ok(Self {
            laws,
            rules: rules(g)?,
            scopes,
            mode,
            split,
        })
    }
    fn query(&self, model: Pin, q: Query, block: Option<Id>) -> Result<Json> {
        let (context, expr) = q;
        let Some(frame) = Frame::resolve(&expr, &self.rules)? else {
            return Ok(json!({"status":"unresolved_binding","context":context,"value":null}));
        };
        let single = expr.len() == 3;
        let key = if self.split && !single {
            Some(context.clone())
        } else {
            None
        };
        let Some(scope) = self.scopes.get(&key) else {
            return Ok(json!({"status":"unknown_context","context":context,"value":null}));
        };
        let winners = if single { vec![0] } else { scope.winners() };
        let trees = frame.alternatives(&self.laws, &winners);
        if trees.len() != 1 {
            return Ok(
                json!({"status":if trees.is_empty(){"inconsistent"}else{"ambiguous"},"value":null,
                "context":context,"scope":scope.id,"trees":trees.len(),"survivors":winners.len()}),
            );
        }
        let scope_id = if single { 0 } else { scope.id };
        let mut row = frame.execute(
            trees.first_key_value().unwrap().0,
            model,
            &context,
            scope_id,
            block,
        )?;
        row["scope"] = json!(scope_id);
        row["context"] = json!(context);
        row["trees"] = json!(1);
        row["survivors"] = if single {
            Json::Null
        } else {
            json!(winners.len())
        };
        Ok(row)
    }
}
pub fn inspect(graph: &Graph<'_>) -> Result<Json> {
    let m = Model::load(graph)?;
    let mut report = train::inspect(graph)?;
    // Replay qualification from the committed lessons. Prediction never
    // invokes this replay and never consults a target to break a tie.
    for edit in fit(graph, vec![])? {
        match edit {
            Edit::PutNode(id, body) if graph.get(id)?.record == body.record() => (),
            Edit::SetRow(id, edges)
                if graph
                    .row(id)?
                    .uses()
                    .iter()
                    .map(|e| e.declaration())
                    .eq(edges.iter().cloned()) => {}
            _ => return Err("scope replay mismatch".into()),
        }
    }
    report["invocation_implementation"] = report["implementation"].clone();
    report["implementation"] = json!(hex(knotrail::pin(
        b"LEARN-STRUCTURE-001/1 weak-4 global ties, exact tree consensus"
    )));
    report["priority_classes"] = json!(["add", "sub", "sub_swapped", "mul"]);
    report["grouping_replayed"] = json!(true);
    report["single_observations"] = report["observations"].clone();
    report["observations"] = json!(
        report["single_observations"].as_u64().unwrap() + m.scopes[&None].support.len() as u64
    );
    report["context_mode"] = json!(m.mode.name());
    report["split"] = json!(m.split);
    report["catalog"] = json!(m.laws);
    report["scopes"] = Json::Array(
        m.scopes
            .values()
            .map(|s| {
                json!({"id":s.id,"context":s.context,"support":s.support,
        "exact":s.scores,"survivors":s.winners(),"active":m.split==s.context.is_some()})
            })
            .collect(),
    );
    Ok(report)
}
pub fn predict(graph: &Graph<'_>, queries: Vec<Query>, block: Option<Id>) -> Result<Json> {
    let m = Model::load(graph)?;
    let rows = queries
        .into_iter()
        .map(|q| m.query(graph.commit(), q, block))
        .collect::<Result<Vec<_>>>()?;
    if block.is_some() && rows[0]["status"] != "missing" {
        return Err("no justified intermediate to withhold".into());
    }
    Ok(
        json!({"ok":true,"protocol":PROTOCOL,"pin":hex(graph.commit()),"state":hex(graph.state()),"split":m.split,"rows":rows}),
    )
}
