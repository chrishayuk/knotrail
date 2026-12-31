//! INVENT-009. Bounded edit induction from before and after graph snapshots.
//! Standalone research fixture, independent of the binary 008 worker.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::{Path, PathBuf},
    time::Instant,
};

#[path = "transform/library.rs"]
mod library;
#[path = "transform/plan.rs"]
mod plan;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Row = [i64; 3];
type Wiring = [usize; 3];
const SAME: Wiring = [0, 1, 2];
const BRANCH: &str = "transform";
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Episode {
    vocabulary: String,
    shared: bool,
    cue: u64,
    salt: Id,
    inputs: Vec<Row>,
    labels: Vec<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prior {
    path: PathBuf,
    pin: String,
}
#[derive(Deserialize, PartialEq, Copy, Clone, Serialize, Debug)]
#[serde(rename_all = "lowercase")]
enum Policy {
    Teach,
    Fresh,
    Fast,
    Random,
    Frequency,
    Order,
    Apply,
    Atomic,
    Global,
    Guard,
    Fused,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        episodes: Vec<Episode>,
        policy: Policy,
        prior: Option<Prior>,
        limit: usize,
        seed: u64,
    },
    Read {
        pin: String,
        inputs: Vec<Row>,
    },
    Bind {
        pin: String,
        program: Id,
        sources: Vec<Id>,
    },
    Audit {
        pin: String,
    },
}
fn row(id: Id, refs: &[Id], key: &str) -> Result<Edit> {
    let links = refs
        .iter()
        .enumerate()
        .map(|(j, target)| {
            let i = 16 * id + j as Id;
            Ok(EdgeDecl {
                id: i,
                target: *target,
                port: 0,
                weight: 1.,
                body: Body::new(key, i, &[])?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Edit::SetRow(id, links))
}
fn targets(g: &Graph<'_>, id: Id, key: &str) -> Result<Vec<Id>> {
    g.row(id)?
        .uses()
        .iter()
        .map(|u| {
            if u.record.label == key {
                Ok(u.target)
            } else {
                Err("invalid edge type".into())
            }
        })
        .collect()
}
fn uint(g: &Graph<'_>, id: Id, key: &str) -> Result<Id> {
    if let Some(Value::Uint(v)) = g.get(id)?.record.get(key) {
        Ok(v)
    } else {
        Err("uint expected".into())
    }
}
fn apply<T: Copy>(w: Wiring, a: [T; 3]) -> [T; 3] {
    w.map(|i| a[i])
}
fn between(from: [Id; 3], to: [Id; 3]) -> Result<Wiring> {
    if from.iter().collect::<BTreeSet<_>>().len() != 3
        || to.iter().collect::<BTreeSet<_>>().len() != 3
    {
        return Err("ambiguous ports".into());
    }
    let mut result = SAME;
    for (j, n) in to.iter().enumerate() {
        result[j] = from.iter().position(|k| k == n).ok_or("foreign operand")?;
    }
    Ok(result)
}
// Three unrelated numeric encodings. Relation masks represent ordered pairs
// from a two-element universe. compose(r,s) follows r, then s.
fn compose(r: i64, s: i64) -> i64 {
    let mut out = 0;
    for i in 0..2 {
        for j in 0..2 {
            for k in 0..2 {
                if r & (1 << (2 * i + j)) != 0 && s & (1 << (2 * j + k)) != 0 {
                    out |= 1 << (2 * i + k);
                }
            }
        }
    }
    out
}
fn compute(kind: &str, [x, y, z]: Row) -> Result<i64> {
    let binary = |a: i64, b: i64| -> Result<i64> {
        match kind {
            "difference" => a
                .checked_mul(2)
                .and_then(|v| v.checked_sub(b))
                .ok_or("overflow".into()),
            "sets" if (0..=255).contains(&a) && (0..=255).contains(&b) => Ok((a | (a << 1)) & b),
            "relations" if (0..16).contains(&a) && (0..16).contains(&b) => Ok(compose(a, b)),
            _ => Err("unsupported vocabulary or input".into()),
        }
    };
    binary(binary(x, y)?, z)
}
fn init(i: usize, e: &Episode) -> Result<Vec<Edit>> {
    if e.inputs.len() != e.labels.len()
        || !(1..=64).contains(&e.labels.len())
        || e.salt >= 100
        || e.cue >= 16
    {
        return Err("episode bounds".into());
    }
    let mut edits = vec![];
    let id = base(i);
    let args = ports(id, e.salt);
    for (k, &n) in args.iter().enumerate() {
        edits.push(Edit::PutNode(
            n,
            Body::new("input", n, &[("source", Value::Uint(k as Id))])?,
        ));
    }
    edits.push(Edit::PutNode(
        id + 1,
        Body::new(
            "demand",
            id + 1,
            &[
                ("cue", Value::Uint(e.cue)),
                ("samples", Value::Uint(e.labels.len() as Id)),
            ],
        )?,
    ));
    edits.push(row(id + 1, &[id + 3], "uses")?);
    if e.shared {
        edits.push(Edit::PutNode(id + 2, Body::new("protected", id + 2, &[])?));
        edits.push(row(id + 2, &[id + 3], "uses")?);
    }
    edits.push(Edit::PutNode(
        id + 3,
        Body::new(&e.vocabulary, id + 3, &[])?,
    ));
    edits.push(row(id + 3, &args, "source")?);
    for (j, (&[x, y, z], &label)) in e.inputs.iter().zip(&e.labels).enumerate() {
        let n = id + 500 + j as Id;
        edits.push(Edit::PutNode(
            n,
            Body::new(
                "case",
                n,
                &[
                    ("x", Value::Int(x)),
                    ("y", Value::Int(y)),
                    ("z", Value::Int(z)),
                    ("label", Value::Int(label)),
                ],
            )?,
        ));
    }
    Ok(edits)
}
fn base(i: usize) -> Id {
    (i as Id + 1) * 1000
}
fn ports(base: Id, salt: Id) -> [Id; 3] {
    SAME.map(|i| base + 10 + salt * 4 + ((i + salt as usize) % 3) as Id)
}
fn binding(g: &Graph<'_>, root: Id) -> Result<Id> {
    let [target]: [Id; 1] = targets(g, root, "uses")?
        .try_into()
        .map_err(|_| "single use")?;
    Ok(target)
}
fn args(g: &Graph<'_>, body: Id) -> Result<[Id; 3]> {
    targets(g, body, "source")?
        .try_into()
        .map_err(|_| "requires ternary body".into())
}
fn execute(g: &Graph<'_>, root: Id, inputs: &[Row]) -> Result<Vec<i64>> {
    let id = binding(g, root)?;
    let ports = args(g, id)?;
    let mut permutation = SAME;
    for (i, n) in ports.into_iter().enumerate() {
        let slot = uint(g, n, "source")? as usize;
        if slot > 2 || g.get(n)?.record.label != "input" {
            return Err("invalid input".into());
        }
        permutation[i] = slot;
    }
    let code = g.get(id)?.record.label;
    inputs
        .iter()
        .map(|&x| compute(code, apply(permutation, x)))
        .collect()
}
fn roots(g: &Graph<'_>) -> Result<Vec<Id>> {
    Ok(g.nodes()?
        .iter()
        .filter(|n| n.record.label == "demand")
        .map(|n| n.id)
        .collect())
}
fn stage(
    path: &Path,
    episodes: Vec<Episode>,
    policy: Policy,
    prior: Option<Prior>,
    limit: usize,
    seed: u64,
) -> Result<J> {
    if path.exists() || !(1..=128).contains(&episodes.len()) || !(1..=5).contains(&limit) {
        return Err("fresh path, 1..128 episodes, 1..5 trials".into());
    }
    let start = Instant::now();
    let mut initial = vec![];
    for (i, e) in episodes.iter().enumerate() {
        initial.extend(init(i, e)?);
    }
    let mut store = Store::new();
    let before = commit(&store, &[], &initial)?;
    let parent = before.clone().admit(&mut store)?;
    let g = Graph::open(&store, parent)?;
    let mut library = library::Library::default();
    if let Some(p) = prior.as_ref() {
        if path == p.path {
            return Err("same graph".into());
        }
        let db = Repository::open(&p.path, Durability::Device)?;
        let s = db.load(Verify::Now)?;
        let source = reopen(&s, &p.pin)?;
        library = library::load(&source, policy)?;
    }
    let mut edits = vec![];
    let mut rows = vec![];
    let mut charged = 0;
    for (i, e) in episodes.iter().enumerate() {
        let root = base(i) + 1;
        let old = execute(&g, root, &e.inputs)?;
        if old == e.labels {
            return Err("unchanged scope".into());
        }
        let (proposal, receipt) = plan::choose(
            e,
            &old,
            &library,
            policy,
            limit,
            seed.wrapping_add(193 * i as u64),
        )?;
        if let Some(w) = proposal {
            let head = binding(&g, root)?;
            let next = if e.shared { base(i) + 4 } else { head };
            let current = args(&g, head)?;
            if e.shared {
                edits.push(Edit::PutNode(
                    next,
                    Body::new(g.get(head)?.record.label, next, &[])?,
                ));
                edits.push(row(root, &[next], "uses")?);
            }
            edits.push(row(next, &apply(w, current), "source")?);
        }
        charged += receipt["work"].as_u64().unwrap();
        rows.push(receipt);
    }
    // A decision record makes an all-refusal run independently replayable.
    edits.push(Edit::PutNode(
        1,
        Body::new("assessment", 1, &[("limit", Value::Uint(limit as Id))])?,
    ));
    let after = commit(&store, &[parent], &edits)?;
    let end = after.clone().admit(&mut store)?;
    let changed = Graph::open(&store, end)?;
    let baseline = Graph::open(&store, parent)?;
    let mut audit = 0;
    for (i, e) in episodes.iter().enumerate() {
        let id = base(i) + 1;
        let old = execute(&baseline, id, &e.inputs)?;
        let expected = if rows[i]["selected"].is_null() {
            &old
        } else {
            &e.labels
        };
        if execute(&changed, id, &e.inputs)? != *expected {
            return Err("cold trial parity".into());
        }
        audit += 2 * e.labels.len();
        if e.shared {
            if execute(&changed, id + 1, &e.inputs)? != old {
                return Err("sibling damage".into());
            }
            audit += e.labels.len();
        }
    }
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish(BRANCH, &before, &[])?;
    repo.publish(BRANCH, &after, &[])?;
    let mut output = json!({"ok":true,"before":hex(parent),"pin":hex(end),"policy":policy,"prior":prior.map(|p|p.pin),"episodes":rows,"work":charged,"audit":audit,"limit":limit});
    if policy == Policy::Teach {
        let (ops, receipt) = library::capture(&baseline, &changed)?;
        let c = commit(&store, &[end], &ops)?;
        output["changed"] = json!(hex(end));
        output["pin"] = json!(hex(c.pin()));
        output["library"] = receipt;
        repo.publish(BRANCH, &c, &[])?;
    }
    output["us"] = json!(start.elapsed().as_micros());
    Ok(output)
}
fn process(path: &Path, q: Request) -> Result<J> {
    match q {
        Request::Fit {
            episodes,
            policy,
            prior,
            limit,
            seed,
        } => stage(path, episodes, policy, prior, limit, seed),
        Request::Bind {
            pin,
            program,
            sources,
        } => {
            let db = Repository::open(path, Durability::Device)?;
            let s = db.load(Verify::Now)?;
            let g = reopen(&s, &pin)?;
            let catalog = library::load(&g, Policy::Apply)?;
            let r = catalog
                .rules
                .iter()
                .find(|r| r.program == program)
                .ok_or("unknown program")?;
            let mut refs: [Id; 3] = sources.try_into().map_err(|_| "arity")?;
            if refs.contains(&0) || refs.iter().collect::<BTreeSet<_>>().len() != 3 {
                return Err("ambiguous occurrence".into());
            }
            let mut trace = vec![];
            for &action in &r.instructions {
                refs = apply(action, refs);
                trace.push(refs);
            }
            Ok(json!({"ok":true,"mapping":program,"references":refs,"trace":trace}))
        }
        Request::Audit { pin } => {
            let db = Repository::open(path, Durability::Device)?;
            let s = db.load(Verify::Now)?;
            let g = reopen(&s, &pin)?;
            let library = library::load(&g, Policy::Apply)?;
            Ok(json!({"ok":true,"rules":library.rules}))
        }
        Request::Read { pin, inputs } => {
            if inputs.len() > 1024 {
                return Err("read bound".into());
            }
            let db = Repository::open(path, Durability::Device)?;
            let s = db.load(Verify::Now)?;
            let g = reopen(&s, &pin)?;
            let mut rows = vec![];
            for id in roots(&g)? {
                let body = binding(&g, id)?;
                let mut sibling = J::Null;
                if g.occurrence(id + 1)?.is_some() {
                    sibling = json!(execute(&g, id + 1, &inputs)?)
                }
                rows.push(json!({"root":id,"body":body,"sources":args(&g,body)?,"answers":execute(&g,id,&inputs)?,"protected":sibling}));
            }
            Ok(json!({"ok":true,"pin":pin,"rows":rows}))
        }
    }
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1).ok_or("transform PATH")?;
    for line in io::stdin().lock().lines() {
        let out = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            out.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observation_ids_do_not_determine_arguments() {
        let a = [101, 3, 407];
        assert_eq!(between(a, [407, 101, 3]).unwrap(), [2, 0, 1]);
        assert!(between(a, [3, 3, 407]).is_err());
        assert!(between(a, [9, 101, 3]).is_err());
    }
    #[test]
    fn compose_both_port_orders() {
        let left = [1, 0, 2];
        let right = [0, 2, 1];
        assert_ne!(apply(right, left), apply(left, right));
        for w in library::all() {
            let ids = [9, 4, 35];
            assert_eq!(apply(w, apply(left, ids)), apply(apply(w, left), ids));
        }
    }
    #[test]
    fn cheap_probe_cannot_exclude_true_program() {
        for w in library::all() {
            for x in [[1, 1, 1], [2, 1, 2], [4, 4, 1], [1, 2, 2]] {
                if apply(w, x) == x {
                    for law in ["difference", "sets", "relations"] {
                        assert_eq!(compute(law, x).unwrap(), compute(law, apply(w, x)).unwrap());
                    }
                }
            }
        }
    }
}
