use super::*;
use grammar::Rules;

pub fn rules(g: &Graph<'_>) -> Result<Rules> {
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
pub fn example(r: Record<'_>) -> Result<Lesson> {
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
    Ok((stored(r)?, expr, y))
}
pub fn example_edits(id: Id, lesson: &Lesson, rules: &Rules) -> Result<[Edit; 2]> {
    let (context, expr, y) = lesson;
    let names = (0..expr.len())
        .map(|i| format!("slot{i}"))
        .collect::<Vec<_>>();
    let mut props = fields(context);
    props.push(("target", Value::Int(*y)));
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
