//! Post hoc direct control. Each branch can inline two independently
//! synthesized fragments with a fixed handoff. No call inside a loop.
use super::hierarchy::{enumerate, grid};
use super::*;
use std::time::Instant;
#[derive(Clone, Copy, Serialize)]
struct Chain {
    a: usize,
    b: Option<usize>,
    ports: [usize; 2],
    cost: usize,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Query {
    Study {
        tasks: Vec<Vec<i64>>,
    },
    Read {
        pin: String,
        root: Id,
        inputs: Vec<[i64; 2]>,
    },
}
fn evaluate(p: &Program, seed: i64, pt: [i64; 2]) -> (Option<i64>, usize) {
    run(p, None, seed, pt, 96, None, None)
}
fn indexed(tasks: Vec<Vec<i64>>, path: &Path) -> Result<J> {
    if path.exists() || tasks.is_empty() || tasks.len() > 64 || tasks.iter().any(|t| t.len() != 49)
    {
        return Err("require fresh path and full grids".into());
    }
    let start = Instant::now();
    let s = enumerate(false);
    let flat = s.groups.iter().collect::<Vec<_>>();
    let points = grid();
    let mut visits = 0u64;
    let mut pairs = 0;
    let mut total = 0;
    let mut index = BTreeMap::new();
    for (a, &(sig, (cost, _, _))) in flat.iter().enumerate() {
        index.insert(
            sig.clone(),
            Chain {
                a,
                b: None,
                ports: [0, 1],
                cost: *cost,
            },
        );
    }
    for (a, &(sig, (cost, _, _))) in flat.iter().enumerate() {
        for (b, &(_, (_, p, seed))) in flat.iter().enumerate() {
            for ports in [[0, 2], [1, 2], [2, 0], [2, 1], [2, 2]] {
                pairs += 1;
                let mut work = *cost;
                let mut out = Vec::with_capacity(49);
                for (&u, &[x, y]) in sig.iter().zip(&points) {
                    let pool = [x, y, u];
                    let (v, w) = evaluate(p, *seed, [pool[ports[0]], pool[ports[1]]]);
                    visits += w as u64;
                    work += w;
                    if let Some(z) = v {
                        out.push(z)
                    } else {
                        break;
                    }
                }
                if out.len() != 49 {
                    continue;
                }
                total += 1;
                let trial = Chain {
                    a,
                    b: Some(b),
                    ports,
                    cost: work,
                };
                let old = index.entry(out).or_insert(trial);
                if old.cost > work {
                    *old = trial
                }
            }
        }
    }
    let setup = start.elapsed().as_micros();
    let mut edits = vec![];
    let mut rows = vec![];
    for (i, y) in tasks.iter().enumerate() {
        let mut best = index.get(y).map(|&c| (c.cost, false, vec![c]));
        let mut probes = 1;
        for (sig, &left) in &index {
            for minus in [false, true] {
                let r: Option<Vec<_>> = sig
                    .iter()
                    .zip(y)
                    .map(|(&a, &t)| {
                        if minus {
                            a.checked_sub(t)
                        } else {
                            t.checked_sub(a)
                        }
                    })
                    .collect();
                if let Some(key) = r {
                    probes += 1;
                    if let Some(&right) = index.get(&key) {
                        let w = left.cost + right.cost + 49;
                        if best.as_ref().is_none_or(|(v, _, _)| *v > w) {
                            best = Some((w, minus, vec![left, right]))
                        }
                    }
                }
            }
        }
        let Some((w, minus, chains)) = best else {
            rows.push(json!({"probes":probes}));
            continue;
        };
        let root = i as Id + 1;
        let label = if chains.len() == 1 {
            "single"
        } else if minus {
            "difference"
        } else {
            "sum"
        };
        edits.push(Edit::PutNode(root, Body::new(label, root, &[])?));
        let mut row = vec![];
        for (j, c) in chains.iter().enumerate() {
            let n = 100 + root * 100 + j as Id * 30;
            let mut parts = vec![];
            edits.push(Edit::PutNode(
                n,
                Body::new(
                    "inline",
                    n,
                    &[
                        ("a", Value::Uint(c.ports[0] as Id)),
                        ("b", Value::Uint(c.ports[1] as Id)),
                    ],
                )?,
            ));
            for (k, program) in std::iter::once(c.a).chain(c.b).enumerate() {
                let base = n + 1 + k as Id * 10;
                let (_, (_, p, seed)) = flat[program];
                super::hierarchy::emit_machine(&mut edits, base, p, *seed, None)?;
                parts.push(super::hierarchy::edge(n, k as Id, base, "fragment", &[])?);
            }
            edits.push(Edit::SetRow(n, parts));
            row.push(super::hierarchy::edge(root, j as Id, n, "inline", &[])?);
        }
        edits.push(Edit::SetRow(root, row));
        rows.push(json!({"root":root,"cost":w,"chains":chains,"minus":minus,"probes":probes}));
    }
    let mut store = Store::new();
    let c = commit(&store, &[], &edits)?;
    let pin = hex(c.clone().admit(&mut store)?);
    Repository::create(path, Durability::Device)?.publish("inline", &c, &[])?;
    Ok(
        json!({"ok":true,"pin":pin,"primitive":s.stats,"pairs":pairs,"total":total,"additional_visits":visits,"keys":index.len(),"steps":rows,"us":{"setup":setup,"lookup_publish":start.elapsed().as_micros()-setup}}),
    )
}
pub(super) fn process(path: &Path, q: Query) -> Result<J> {
    let (pin, root, inputs) = match q {
        Query::Study { tasks } => return indexed(tasks, path),
        Query::Read { pin, root, inputs } => (pin, root, inputs),
    };
    if inputs.len() > 4096 {
        return Err("too many points".into());
    }
    let store = Repository::open(path, Durability::Device)?.load(Verify::Now)?;
    let g = reopen(&store, &pin)?;
    let label = g.get(root)?.record.label;
    let mut chains = vec![];
    for c in g.row(root)?.uses() {
        let n = g.get(c.target)?.record;
        let (Some(Value::Uint(a @ 0..=2)), Some(Value::Uint(b @ 0..=2))) = (n.get("a"), n.get("b"))
        else {
            return Err("binding".into());
        };
        let mut parts = vec![];
        for m in g.row(c.target)?.uses() {
            parts.push(load_at(&g, m.target.checked_sub(1).ok_or("id")?, 0)?)
        }
        if !(1..=2).contains(&parts.len()) {
            return Err("chain".into());
        }
        chains.push((parts, a as usize, b as usize));
    }
    if chains.len()
        != match label {
            "single" => 1,
            "sum" | "difference" => 2,
            _ => return Err("root".into()),
        }
    {
        return Err("arity".into());
    }
    let mut answers = vec![];
    for [x, y] in inputs {
        let mut work = 0;
        let mut answer = None;
        for (i, (parts, a, b)) in chains.iter().enumerate() {
            let (mut z, w) = evaluate(&parts[0].0, parts[0].2, [x, y]);
            work += w;
            if let (Some(u), Some(next)) = (z, parts.get(1)) {
                let pool = [x, y, u];
                let (v, w) = evaluate(&next.0, next.2, [pool[*a], pool[*b]]);
                z = v;
                work += w;
            }
            if i == 0 {
                answer = z
            } else {
                work += 1;
                answer = answer.zip(z).and_then(|(l, r)| {
                    if label == "sum" {
                        l.checked_add(r)
                    } else {
                        l.checked_sub(r)
                    }
                });
            }
            if answer.is_none() {
                break;
            }
        }
        answers.push((answer, work));
    }
    Ok(json!({"ok":true,"answers":answers}))
}
