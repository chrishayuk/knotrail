use super::*;
use std::collections::BTreeMap;

struct Rule {
    id: Id,
    code: Option<usize>,
}
fn apply(rules: &BTreeMap<String, Rule>, model: Pin, q: Query) -> Result<Json> {
    let (x, a, y, tail) = match q {
        Query::One(x, a, y) => (x, a, y, None),
        Query::Two(x, a, y, b, z) => (x, a, y, Some((b, z))),
    };
    let mut literals = vec![(1, x), (3, y)];
    let mut calls = vec![(2, a, [1, 3])];
    if let Some((b, z)) = tail {
        literals.push((5, z));
        calls.push((4, b, [2, 5]));
    }
    let mut edits = vec![];
    for (id, value) in literals {
        edits.push(Edit::PutNode(
            id,
            Body::new("literal", id, &[("value", Value::Int(value))])?,
        ));
    }
    let mut decisions = vec![];
    let mut last = 0;
    for (id, cue, mut operands) in calls {
        let Some(rule) = rules.get(&cue) else {
            return Ok(json!({"status":"unknown","cue":cue,"value":null}));
        };
        let Some(code) = rule.code else {
            return Ok(json!({"status":"unresolved","cue":cue,"decision":rule.id,"value":null}));
        };
        if code % 2 == 1 {
            operands.swap(0, 1);
        }
        edits.push(Edit::PutNode(
            id,
            Body::new(
                OPS[code / 2],
                id,
                &[
                    ("cue", Value::Text(&cue)),
                    ("decision", Value::Uint(rule.id)),
                    ("enabled", Value::Bool(true)),
                    ("model", Value::Text(&hex(model))),
                ],
            )?,
        ));
        edits.push(Edit::SetRow(
            id,
            vec![edge(2 * id, operands[0])?, edge(2 * id + 1, operands[1])?],
        ));
        decisions.push(json!({"cue":cue,"decision":rule.id,"call":id,"sources":operands,"binding":train::binding(code)}));
        last = id;
    }
    let mut store = Store::new();
    let p = commit(&store, &[], &edits)?.admit(&mut store)?;
    let execution = execution::receipt(&store, &Graph::open(&store, p)?)?;
    let output = execution["calls"]
        .as_array()
        .and_then(|rows| rows.iter().find(|c| c["id"] == last))
        .ok_or("missing output")?;
    Ok(
        json!({"status":"ok","value":output["value"],"result":output["result"],"bindings":decisions,"execution":execution}),
    )
}
pub fn run(graph: &Graph<'_>, queries: Vec<Query>) -> Result<Json> {
    let fixed = train::fixed(graph)?;
    let mut rules = BTreeMap::new();
    for node in graph.nodes()? {
        let r = node.record;
        if r.label == "decision" {
            rules.insert(
                train::cue(r)?.to_owned(),
                Rule {
                    id: node.id,
                    code: train::choice(r)?,
                },
            );
        }
    }
    let model = graph.commit();
    let rows = queries
        .into_iter()
        .map(|q| apply(&rules, model, q))
        .collect::<Result<Vec<_>>>()?;
    Ok(
        json!({"ok":true,"protocol":PROTOCOL,"pin":hex(model),"state":hex(graph.state()),"fixed_order":fixed,"rows":rows}),
    )
}
