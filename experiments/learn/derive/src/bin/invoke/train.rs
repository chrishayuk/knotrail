use super::*;
use knotrail::{
    compute::{Call, Operations, Options, Session},
    pin,
};
use std::collections::{BTreeMap, BTreeSet};

const FIRST: Id = 1 << 48;
const UNKNOWN: i64 = -1;
const PENDING: i64 = -2;

pub fn fixed(graph: &Graph<'_>) -> Result<bool> {
    let r = graph.get(1)?.record;
    match (r.label, r.get("fixed")) {
        ("policy", Some(Value::Bool(b))) => Ok(b),
        _ => Err("not an invocation model".into()),
    }
}
pub fn cue<'a>(r: Record<'a>) -> Result<&'a str> {
    match r.get("cue") {
        Some(Value::Text(t)) => Ok(t),
        _ => Err("missing cue".into()),
    }
}
pub fn choice(r: Record<'_>) -> Result<Option<usize>> {
    match r.get("choice") {
        Some(Value::Int(UNKNOWN)) => Ok(None),
        Some(Value::Int(c @ 0..=5)) => Ok(Some(c as usize)),
        _ => Err("unfrozen decision".into()),
    }
}

#[derive(Default)]
struct Fit(execution::Arithmetic);
impl Operations for Fit {
    type Value = Option<i64>;
    type Error = &'static str;
    fn version(&self) -> Pin {
        pin(b"learn-invoke/1 derive/1 perfect agreement, commutative ties in written order")
    }
    fn identity(&self, v: &Self::Value) -> Pin {
        self.0.identity(v)
    }
    fn run(&self, c: Call<'_, Self::Value>) -> std::result::Result<Self::Value, Self::Error> {
        let read = |i: usize| {
            c.inputs[i]
                .value()
                .copied()
                .flatten()
                .ok_or("missing evidence")
        };
        match c.node.record.label {
            "policy" | "example" | "scope" | "configuration" => Ok(None),
            "score" => {
                let mut exact = 0;
                for i in (0..c.inputs.len()).step_by(2) {
                    exact += i64::from(read(i)? == read(i + 1)?);
                }
                Ok(Some(exact))
            }
            "decision" => {
                let Some(Value::Int(n)) = c.node.record.get("count") else {
                    return Err("missing count");
                };
                let mut compatible = BTreeSet::new();
                for i in 0..c.inputs.len() {
                    let score = read(i)?;
                    if score == n {
                        let code = if c.inputs.len() == 3 { 2 * i } else { i };
                        compatible.insert(canonical(code));
                    }
                }
                let result = if compatible.len() == 1 {
                    Some(*compatible.first().unwrap() as i64)
                } else {
                    None
                };
                if let Some(Value::Int(frozen)) = c.node.record.get("choice") {
                    if frozen != PENDING && frozen != result.unwrap_or(UNKNOWN) {
                        return Err("stored choice differs from replay");
                    }
                }
                Ok(result)
            }
            _ => self.0.run(c),
        }
    }
}

fn canonical(code: usize) -> usize {
    match code {
        1 => 0,
        5 => 4,
        _ => code,
    }
}
fn offers(fixed: bool) -> impl Iterator<Item = usize> {
    (0..6).filter(move |i| !fixed || i % 2 == 0)
}
fn decision(id: Id, cue: &str, n: i64, code: i64) -> Result<Edit> {
    Ok(Edit::PutNode(
        id,
        Body::new(
            "decision",
            id,
            &[
                ("choice", Value::Int(code)),
                ("count", Value::Int(n)),
                ("cue", Value::Text(cue)),
            ],
        )?,
    ))
}
fn count(record: Record<'_>) -> Result<i64> {
    match record.get("count") {
        Some(Value::Int(n)) => Ok(n),
        _ => Err("missing count".into()),
    }
}

// Per-observation IDs never move. Decisions are named by the first supporting
// observation. Append extends the affected score rows without renumbering uses.
pub fn extend(prior: Option<&Graph<'_>>, data: &[Observation], fixed: bool) -> Result<Vec<Edit>> {
    let mut edits = vec![];
    let mut seen = 0;
    let mut definitions = BTreeMap::new();
    if let Some(g) = prior {
        for n in g.nodes()? {
            if n.record.label == "decision" {
                let size = count(n.record)?;
                seen += size as u64;
                definitions.insert(cue(n.record)?.to_owned(), (n.id, size));
            }
        }
    } else {
        edits.push(Edit::PutNode(
            1,
            Body::new("policy", 1, &[("fixed", Value::Bool(fixed))])?,
        ));
    }
    let mut changed: BTreeMap<String, Vec<Id>> = BTreeMap::new();
    for (i, (x, name, y, target)) in data.iter().enumerate() {
        if name.is_empty() {
            return Err("empty cue".into());
        }
        let k = seen + i as u64 + 1;
        let id = 16 * k;
        let group = definitions.entry(name.clone()).or_insert((FIRST + id, 0));
        group.1 += 1;
        changed.entry(name.clone()).or_default().push(id);
        for (j, v) in [*x, *y, *target].into_iter().enumerate() {
            let node = id + j as u64;
            edits.push(Edit::PutNode(
                node,
                Body::new(
                    "literal",
                    node,
                    &[("cue", Value::Text(name)), ("value", Value::Int(v))],
                )?,
            ));
        }
        for code in offers(fixed) {
            let call = id + 3 + code as u64;
            let offset = 4 * call;
            let order = code as u64 % 2;
            edits.push(Edit::PutNode(
                call,
                Body::new(OPS[code / 2], call, &[("enabled", Value::Bool(true))])?,
            ));
            edits.push(Edit::SetRow(
                call,
                vec![edge(offset, id + order)?, edge(offset + 1, id + 1 - order)?],
            ));
        }
    }
    for (name, new) in changed {
        let (def, n) = definitions[&name];
        let mut candidates = vec![];
        for code in offers(fixed) {
            let score = def + 1 + code as u64;
            let mut row = vec![];
            if let Some(g) = prior {
                if g.occurrence(score)?.is_some() {
                    row.extend(g.row(score)?.uses().iter().map(|e| e.declaration()));
                }
            }
            for &id in &new {
                let call = id + 3 + code as u64;
                row.extend([edge(4 * call + 2, call)?, edge(4 * call + 3, id + 2)?]);
            }
            edits.push(Edit::PutNode(
                score,
                Body::new("score", score, &[("candidate", Value::Uint(code as u64))])?,
            ));
            edits.push(Edit::SetRow(score, row));
            candidates.push(edge(score, score)?);
        }
        edits.push(decision(def, &name, n, PENDING)?);
        edits.push(Edit::SetRow(def, candidates));
    }
    Ok(edits)
}
fn evaluate(graph: &Graph<'_>) -> Result<Session<Fit>> {
    let mut session =
        Session::new(Fit::default(), graph, Options::DEFAULT).map_err(|e| format!("{e:?}"))?;
    session.observe(graph, []).map_err(|e| format!("{e:?}"))?;
    Ok(session)
}
pub fn freeze(graph: &Graph<'_>, edits: &mut [Edit]) -> Result<()> {
    let session = evaluate(graph)?;
    for edit in edits {
        if let Edit::PutNode(id, body) = edit {
            let record = body.record();
            if record.label == "decision" {
                let selected = session
                    .value(0, *id)
                    .ok_or("no decision")?
                    .unwrap_or(UNKNOWN);
                *edit = decision(*id, cue(record)?, count(record)?, selected)?;
            }
        }
    }
    Ok(())
}
pub fn binding(code: usize) -> Json {
    json!({"op":OPS[code/2],"order":if code.is_multiple_of(2) {[0,2]}else{[2,0]}})
}
pub fn inspect(graph: &Graph<'_>) -> Result<Json> {
    let fixed = fixed(graph)?;
    let session = evaluate(graph)?;
    let mut decisions = vec![];
    let mut total = 0;
    for node in graph.nodes()? {
        if node.record.label != "decision" {
            continue;
        }
        let n = count(node.record)?;
        total += n;
        let mut scores = vec![];
        let mut compatible = BTreeSet::new();
        for code in offers(fixed) {
            let score = node.id + 1 + code as u64;
            let exact = session
                .value(0, score)
                .copied()
                .flatten()
                .ok_or("missing score")?;
            if exact == n {
                compatible.insert(canonical(code));
            }
            scores.push(
                json!({"score_id":score,"binding":binding(code),"exact":exact,"available":n}),
            );
        }
        let support = graph
            .row(node.id + 1)?
            .uses()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[1].target)
            .collect::<Vec<_>>();
        let reason = match compatible.len() {
            0 => "inconsistent",
            1 => "accepted",
            _ => "ambiguous",
        };
        decisions.push(json!({"id":node.id,"cue":cue(node.record)?,"reason":reason,"support":support,"candidates":scores,
            "binding":choice(node.record)?.map(binding),"provenance":hex(session.provenance(0,node.id).ok_or("missing history")?)}));
    }
    Ok(
        json!({"ok":true,"protocol":PROTOCOL,"pin":hex(graph.commit()),"state":hex(graph.state()),
        "parents":graph.parents()?.into_iter().map(hex).collect::<Vec<_>>(),"fixed_order":fixed,"observations":total,
        "implementation":hex(session.operations().version()),"decisions":decisions}),
    )
}
