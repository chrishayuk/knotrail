//! Minimum-conjunction cover fitted to observed graph differences.
use super::*;
#[derive(Serialize)]
pub(super) struct Rule {
    pub(super) program: Id,
    pub(super) mask: u8,
    pub(super) value: u8,
    pub(super) key: usize,
    pub(super) slots: Option<[usize; 2]>,
}
pub(super) fn bits(s: &native::Site) -> u8 {
    s.features
        .iter()
        .enumerate()
        .fold(0, |x, (i, &b)| x | ((b as u8) << i))
}
pub(super) fn detect(a: &Graph<'_>, b: &Graph<'_>, roots: &[[Id; 2]]) -> Result<(Vec<Edit>, J)> {
    let mut examples = vec![];
    for &[root, _] in roots {
        let old = native::compile(a, root)?;
        let new = native::compile(b, root)?;
        if old.sites.len() != new.sites.len() {
            return Err("shape mismatch".into());
        }
        for (x, y) in old.sites.iter().zip(&new.sites) {
            let action = if x.id != y.id {
                Some(
                    EDITS
                        .iter()
                        .position(|pair| pair.map(|i| x.inputs[i]) == y.inputs)
                        .ok_or("unrecognised change")?,
                )
            } else {
                None
            };
            examples.push((bits(x), action, x.id, y.id));
        }
    }
    let mut edits = vec![];
    let mut receipts = vec![];
    let mut checks = 0;
    for (key, slots) in EDITS.iter().enumerate() {
        let mut pending: BTreeSet<_> = examples
            .iter()
            .enumerate()
            .filter_map(|(i, row)| (row.1 == Some(key)).then_some(i))
            .collect();
        while !pending.is_empty() {
            let mut best = None;
            for mask in 1u8..64 {
                for v in 0u8..64 {
                    if v & !mask != 0 {
                        continue;
                    }
                    let mut hit = 0usize;
                    let mut valid = true;
                    for (i, &(f, k, _, _)) in examples.iter().enumerate() {
                        checks += 1;
                        if f & mask == v {
                            if k != Some(key) {
                                valid = false;
                                break;
                            }
                            hit += usize::from(pending.contains(&i));
                        }
                    }
                    if valid && hit >= 3 {
                        let score = (std::cmp::Reverse(hit), mask.count_ones(), mask, v);
                        best = Some(best.map_or(score, |b| score.min(b)));
                    }
                }
            }
            let Some((_, _, mask, value)) = best else {
                return Err("no supported exact predicate".into());
            };
            let head = 100 + receipts.len() as Id * 1000;
            let origins: Vec<_> = pending
                .iter()
                .copied()
                .filter(|i| examples[*i].0 & mask == value)
                .collect();
            for (j, i) in origins.iter().enumerate() {
                pending.remove(i);
                let (_, _, from, to) = examples[*i];
                let id = head + 10 + j as Id;
                edits.push(Edit::PutNode(id, Body::new("origin", id, &[])?));
                edits.push(native::links(id, &[head, from, to], "evidence")?);
            }
            let mut tests = vec![];
            for i in 0..6 {
                if (mask >> i) & 1 != 0 {
                    let t = head + 1 + i;
                    edits.push(Edit::PutNode(
                        t,
                        Body::new(
                            "condition",
                            t,
                            &[
                                ("attribute", Value::Uint(i)),
                                ("expected", Value::Uint((value >> i) as Id & 1)),
                            ],
                        )?,
                    ));
                    tests.push(t)
                }
            }
            let action = head + 7;
            edits.push(Edit::PutNode(action, Body::new("action", action, &[])?));
            for (i, j) in slots.iter().enumerate() {
                let id = head + 8 + i as Id;
                edits.push(Edit::PutNode(
                    id,
                    Body::new("source", id, &[("index", Value::Uint(*j as Id))])?,
                ));
            }
            edits.push(native::links(action, &[head + 8, head + 9], "port")?);
            tests.push(action);
            edits.push(Edit::PutNode(
                head,
                Body::new(
                    "rule",
                    head,
                    &[
                        ("order", Value::Uint(key as Id)),
                        ("support", Value::Uint(origins.len() as Id)),
                    ],
                )?,
            ));
            edits.push(native::links(head, &tests, "instruction")?);
            receipts.push(json!({"head":head,"mask":mask,"value":value,"action":slots,"support":origins.len()}));
        }
    }
    if receipts.is_empty() {
        return Err("no recurring edit".into());
    }
    Ok((
        edits,
        json!({"samples":examples.len(),"checks":checks,"rules":receipts}),
    ))
}
pub(super) fn load(g: &Graph<'_>, order: bool) -> Result<Vec<Rule>> {
    let mut out = vec![];
    for node in g.nodes()? {
        if node.record.label != "rule" {
            continue;
        }
        let head = node.id;
        let mut code = native::refs(g, head, "instruction")?;
        let op = code.pop().ok_or("rule arity")?;
        let mut mask = 0;
        let mut value = 0;
        for n in code {
            let k = native::uint(g, n, "attribute")?;
            let b = native::uint(g, n, "expected")?;
            if k >= 6 || b > 1 || mask & (1 << k) != 0 {
                return Err("invalid predicate".into());
            }
            mask |= 1 << k;
            value |= (b as u8) << k;
        }
        let key = native::uint(g, head, "order")? as usize;
        if key >= 3 || mask == 0 || native::uint(g, head, "support")? < 3 {
            return Err("rule".into());
        }
        let slots = if order {
            None
        } else {
            let p = native::refs(g, op, "port")?;
            if p.len() != 2 {
                return Err("arity".into());
            }
            let s = [
                native::uint(g, p[0], "index")? as usize,
                native::uint(g, p[1], "index")? as usize,
            ];
            if s != EDITS[key] {
                return Err("wiring".into());
            }
            Some(s)
        };
        out.push(Rule {
            program: head,
            mask,
            value,
            key,
            slots,
        });
    }
    if out.is_empty() {
        return Err("no rule".into());
    }
    Ok(out)
}
