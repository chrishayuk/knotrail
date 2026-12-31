//! Closed development control. Learn a port mapping from two consecutive
//! snapshots of a private correction. Reapply as a proposal on another graph.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Prior {
    path: std::path::PathBuf,
    pin: String,
    program: Id,
}

fn operands(g: &Graph<'_>, id: Id) -> Result<Vec<Id>> {
    let row = g.row(id)?;
    if row.uses().len() != 2 || row.uses().iter().any(|u| u.record.label != "operand") {
        return Err("only two ordered operands".into());
    }
    Ok(row.uses().iter().map(|u| u.target).collect())
}

pub(in super::super) fn capture(path: &Path, pin: String, root: Id) -> Result<J> {
    let mut repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let after = reopen(&s, &pin)?;
    let p = after.commit();
    if repo.head("hierarchy")? != Some(p) {
        return Err("stale correction".into());
    }
    let parents = after.parents()?;
    let [parent] = parents.as_slice() else {
        return Err("need one predecessor".into());
    };
    let before = Graph::open(&s, *parent)?;
    for g in [&before, &after] {
        if g.get(root)?.record.label != "binding" || g.row(root)?.uses().len() != 1 {
            return Err("binding".into());
        }
    }
    let from = before.row(root)?.uses()[0].target;
    let to = after.row(root)?.uses()[0].target;
    let local = to != from;
    if local
        && (before.occurrence(to)?.is_some()
            || operands(&before, from)? != operands(&after, from)?
            || before.get(from)?.record != after.get(from)?.record)
    {
        return Err("not a fresh local copy".into());
    }
    let src = operands(&before, from)?;
    let dst = operands(&after, to)?;
    if src[0] == src[1] || dst[0] == dst[1] {
        return Err("ambiguous operand".into());
    }
    let keep = before.get(from)?.record.label == after.get(to)?.record.label;
    let operator = if keep {
        ""
    } else {
        after.get(to)?.record.label
    };
    if keep && src == dst {
        return Err("unchanged transform".into());
    }
    let mut data = vec![];
    let head = after.nodes()?.iter().map(|n| n.id).max().ok_or("empty")? + 1;
    let mut edges = vec![];
    let mut ports = vec![];
    for (k, target) in dst.iter().enumerate() {
        let slot = src.iter().position(|v| v == target).ok_or("new input")? as u64;
        let port = head + 1 + k as u64;
        ports.push(slot);
        data.push(Edit::PutNode(
            port,
            Body::new("port", port, &[("slot", Value::Uint(slot))])?,
        ));
        edges.push(edge(head, k as Id, port, "connect", &[])?);
    }
    data.push(Edit::PutNode(
        head,
        Body::new(
            "rewrite",
            head,
            &[
                ("local", Value::Bool(local)),
                ("operator", Value::Text(operator)),
                ("source", Value::Uint(root)),
            ],
        )?,
    ));
    data.push(Edit::SetRow(head, edges));
    let c = commit(&s, &[p], &data)?;
    repo.publish("hierarchy", &c, &[])?;
    Ok(
        json!({"ok":true,"pin":hex(c.pin()),"before":hex(*parent),"after":pin,"program":head,"local":local,"operator":operator,"ports":ports}),
    )
}
pub(super) type Proposal = (&'static str, Id, String, Vec<Edit>);
pub(super) fn apply(prior: Prior, g: &Graph<'_>, root: Id, fresh: Id) -> Result<Proposal> {
    let f = Repository::open(&prior.path, Durability::Device)?;
    let s = f.load(Verify::Now)?;
    let rules = reopen(&s, &prior.pin)?;
    let spec = rules.get(prior.program)?.record;
    let links = rules.row(prior.program)?;
    let (Some(Value::Bool(local)), Some(Value::Text(name))) =
        (spec.get("local"), spec.get("operator"))
    else {
        return Err("recipe".into());
    };
    if spec.label != "rewrite" || links.uses().len() != 2 {
        return Err("rewrite arity".into());
    }
    let mut binding = g.row(root)?.uses()[0].declaration();
    let body = binding.target;
    let args = operands(g, body)?;
    let to = if local { fresh } else { body };
    let op = if name.is_empty() {
        g.get(body)?.record.label
    } else {
        name
    };
    if ![Op::Gate, Op::Union, Op::Except, Op::Meet, Op::Move]
        .iter()
        .any(|x| x.name() == op)
    {
        return Err("unsupported operator".into());
    }
    let mut uses = vec![];
    let mut seen = BTreeSet::new();
    for (i, u) in links.uses().iter().enumerate() {
        let port = rules.get(u.target)?.record;
        let Some(Value::Uint(j)) = port.get("slot") else {
            return Err("operand".into());
        };
        if u.record.label != "connect" || port.label != "port" || j > 1 || !seen.insert(j) {
            return Err("invalid wiring".into());
        }
        uses.push(edge(to, i as Id, args[j as usize], "operand", &[])?)
    }
    let mut changes = vec![
        Edit::PutNode(to, Body::new(op, to, &[])?),
        Edit::SetRow(to, uses),
    ];
    if local {
        binding.target = to;
        changes.push(Edit::ReplaceEdge(binding));
    }
    Ok(("transferred", to, op.into(), changes))
}
