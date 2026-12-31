//! Detect repeated accepted corrections, then compile order-only and executable views.
use super::*;
#[derive(Default, Debug, Serialize)]
pub(super) struct Rule {
    pub(super) key: usize,
    pub(super) program: Id,
    pub(super) context: BTreeMap<Id, usize>,
    pub(super) parents: Vec<Id>,
    pub(super) instructions: Vec<Wiring>,
}
#[derive(Default)]
pub(super) struct Library {
    pub(super) rules: Vec<Rule>,
}
pub(super) fn all() -> Vec<Wiring> {
    let mut choices = vec![];
    for a in 0..3 {
        for b in 0..3 {
            if a != b {
                let x = [a, b, 3 - a - b];
                if x != SAME {
                    choices.push(x)
                }
            }
        }
    }
    choices
}
fn emit(ops: &mut Vec<Edit>, id: Id, code: Wiring, origins: &[Id], parents: &[Id]) -> Result<()> {
    let key = all().iter().position(|x| *x == code).ok_or("identity")?;
    ops.push(Edit::PutNode(
        id,
        Body::new(
            "mapping",
            id,
            &[
                ("key", Value::Uint(key as Id)),
                ("observed", Value::Uint(origins.len() as Id)),
            ],
        )?,
    ));
    let mut refs = vec![];
    for (i, k) in code.into_iter().enumerate() {
        let slot = id + 1 + i as Id;
        ops.push(Edit::PutNode(
            slot,
            Body::new("slot", slot, &[("argument", Value::Uint(k as Id))])?,
        ));
        refs.push(slot);
    }
    ops.push(row(id, &refs, "connect")?);
    if !parents.is_empty() {
        ops.push(Edit::PutNode(id + 4, Body::new("derivation", id + 4, &[])?));
        ops.push(row(id + 4, parents, "calls")?);
    }
    for &root in origins {
        // Evidence references are outside the executable mapping.
        let receipt = root + 600;
        ops.push(Edit::PutNode(receipt, Body::new("origin", receipt, &[])?));
        ops.push(row(receipt, &[root, id], "supports")?);
    }
    Ok(())
}
pub(super) fn capture(before: &Graph<'_>, after: &Graph<'_>) -> Result<(Vec<Edit>, J)> {
    let mut history = BTreeMap::<Wiring, Vec<Id>>::new();
    for root in roots(before)? {
        let old = binding(before, root)?;
        let new = binding(after, root)?;
        if before.get(old)?.record.label != after.get(new)?.record.label {
            return Err("operator change".into());
        }
        let slots = between(args(before, old)?, args(after, new)?)?;
        if slots != SAME {
            history.entry(slots).or_default().push(root);
        }
    }
    let mut rules = BTreeMap::new();
    let mut ops = vec![];
    let mut receipts = vec![];
    for (&slots, origins) in &history {
        if origins.len() < 2 {
            continue;
        }
        let id = 200000 + rules.len() as Id * 10;
        emit(&mut ops, id, slots, origins, &[])?;
        rules.insert(slots, id);
        receipts.push(json!({"program":id,"order":slots,"origins":origins}));
    }
    let atomic = rules.clone();
    let mut considered = 0;
    // One generation only. Distinct surviving compositions are retained,
    // with no new offer to compose any derived edit.
    for (&l, &a) in &atomic {
        for (&r, &b) in &atomic {
            considered += 1;
            let w = apply(r, l);
            if w == SAME || rules.contains_key(&w) {
                continue;
            }
            let id = 200000 + rules.len() as Id * 10;
            emit(&mut ops, id, w, &[], &[a, b])?;
            rules.insert(w, id);
            receipts.push(json!({"program":id,"order":w,"parents":[a,b]}));
        }
    }
    if ops.is_empty() {
        return Err("no recurring correction".into());
    }
    Ok((
        ops,
        json!({"atomic":atomic.len(),"distinct":history.len(),"attempts":considered,"programs":receipts}),
    ))
}
fn wiring(g: &Graph<'_>, id: Id) -> Result<Wiring> {
    let slots = targets(g, id, "connect")?;
    if slots.len() != 3 {
        return Err("mapping arity".into());
    }
    let mut seen = BTreeSet::new();
    let mut w = SAME;
    for (i, k) in slots.into_iter().enumerate() {
        let n = uint(g, k, "argument")? as usize;
        if g.get(k)?.record.label != "slot" || n > 2 || !seen.insert(n) {
            return Err("invalid wiring".into());
        }
        w[i] = n;
    }
    Ok(w)
}
pub(super) fn load(g: &Graph<'_>, policy: Policy) -> Result<Library> {
    let mut rules = vec![];
    let nodes = g.nodes()?;
    for node in &nodes {
        if node.record.label != "mapping" {
            continue;
        }
        let id = node.id;
        let mut context = BTreeMap::new();
        for event in nodes.iter().filter(|v| v.record.label == "origin") {
            let links = targets(g, event.id, "supports")?;
            if links.len() != 2 {
                return Err("origin arity".into());
            }
            if links[1] == id {
                *context.entry(uint(g, links[0], "cue")?).or_insert(0) += 1;
            }
        }
        let parents = if g.occurrence(id + 4)?.is_some() {
            targets(g, id + 4, "calls")?
        } else {
            vec![]
        };
        let key = uint(g, id, "key")? as usize;
        if key >= 5 || (parents.is_empty() && context.values().sum::<usize>() < 2) {
            return Err("insufficient support".into());
        }
        // Order and Frequency read rank metadata only. Neither loads a single slot.
        let instructions = if matches!(policy, Policy::Order | Policy::Frequency) {
            vec![]
        } else if parents.is_empty() || policy == Policy::Fused {
            vec![wiring(g, id)?]
        } else {
            if parents.len() != 2 || parents.iter().any(|p| *p >= id) {
                return Err("composition depth".into());
            }
            vec![wiring(g, parents[0])?, wiring(g, parents[1])?]
        };
        rules.push(Rule {
            key,
            program: id,
            context,
            parents,
            instructions,
        });
    }
    if rules.is_empty() {
        return Err("empty library".into());
    }
    Ok(Library { rules })
}
