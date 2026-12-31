//! INVENT-002. Enumerate reachable labelled instruction graphs up to renaming.
//! No repeat instruction, designated counter, prescribed update order or loop body.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Program = Vec<Step>;
#[path = "transition/hierarchy.rs"]
mod hierarchy;
#[path = "transition/inline.rs"]
mod inline;
#[path = "transition/invention.rs"]
mod invention;
#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Step {
    op: usize,
    dst: usize,
    src: usize,
    next: [usize; 2],
}
const OPS: [&str; 5] = ["zero", "copy", "add", "subtract", "call"];
// R0 and R1 are writable inputs, R2 is scratch/output. Remaining sources are read-only.
fn run(
    p: &[Step],
    prior: Option<&(Program, usize, i64)>,
    seed: i64,
    [x, y]: [i64; 2],
    fuel: usize,
    cut: Option<[usize; 2]>,
    mut trace: Option<&mut Vec<J>>,
) -> (Option<i64>, usize) {
    let mut r = [x, y, seed, x, y, 1];
    let mut pc = 0;
    let mut nested = 0;
    for t in 0..fuel {
        let Some(&Step { op, dst, src, next }) = p.get(pc) else {
            return (Some(r[2]), t + nested);
        };
        let branch = usize::from(op == 0 && r[dst] != 0);
        if cut == Some([pc, branch]) {
            return (None, t + 1 + nested);
        }
        let operand = if src >= 6 {
            i64::from(r[src - 6] != 0)
        } else {
            r[src]
        };
        let value = match op {
            0 => Some(r[dst]),
            1 => Some(operand),
            2 => r[dst].checked_add(operand),
            3 => r[dst].checked_sub(operand),
            _ => {
                let Some((program, budget, start)) = prior else {
                    return (None, t + 1 + nested);
                };
                let (answer, work) = run(
                    program,
                    None,
                    *start,
                    [operand, r[dst]],
                    *budget,
                    None,
                    None,
                );
                if let Some(log) = trace.as_mut() {
                    log.push(json!({"site":pc,"step":t,"args":[operand,r[dst]],"answer":answer,"visits":work}));
                }
                nested += work;
                answer
            }
        };
        let Some(v) = value else {
            return (None, t + 1 + nested);
        };
        r[dst] = v;
        if let Some(ref mut log) = trace {
            log.push(json!([pc, branch, next[branch], &r[..3]]))
        }
        pc = next[branch];
    }
    ((pc == p.len()).then_some(r[2]), fuel + nested)
}
#[derive(Default, Serialize)]
struct Stats {
    graphs: usize,
    candidates: usize,
    visits: usize,
    fitted: usize,
    total: usize,
}
#[derive(Default)]
struct Search {
    stats: Stats,
    last_equal: bool,
    indirect: bool,
    prior: Option<(Program, usize, i64)>,
    seed: i64,
    groups: BTreeMap<Vec<i64>, (usize, Program, i64)>,
    lessons: Vec<[i64; 3]>,
    pool: Vec<[i64; 2]>,
    fuel: usize,
    sources: usize,
    unit: bool,
    cycles: bool,
}
impl Search {
    fn test(&mut self, p: &[Step]) {
        self.stats.candidates += 1;
        for &[x, y, z] in &self.lessons {
            let (a, v) = run(
                p,
                self.prior.as_ref(),
                self.seed,
                [x, y],
                self.fuel,
                None,
                None,
            );
            self.stats.visits += v;
            if a != Some(z) {
                return;
            }
        }
        self.stats.fitted += 1;
        let mut out = Vec::new();
        let mut work = 0;
        for &point in &self.pool {
            let (a, v) = run(
                p,
                self.prior.as_ref(),
                self.seed,
                point,
                self.fuel,
                None,
                None,
            );
            self.stats.visits += v;
            work += v;
            let Some(z) = a else { return };
            out.push(z);
        }
        self.stats.total += 1;
        let e = self
            .groups
            .entry(out)
            .or_insert_with(|| (work, p.to_vec(), self.seed));
        if work < e.0 || (self.last_equal && work == e.0) {
            *e = (work, p.to_vec(), self.seed)
        }
    }
    fn label(
        &mut self,
        p: &mut [Step],
        i: usize,
        mask: usize,
        visit: &mut impl FnMut(&mut Self, &[Step]),
    ) {
        if i == p.len() {
            visit(self, p);
            return;
        }
        for d in 0..3 {
            p[i].dst = d;
            if mask >> i & 1 != 0 {
                p[i].op = 0;
                self.label(p, i + 1, mask, visit);
            } else {
                for op in 1..=(3 + usize::from(self.prior.is_some())) {
                    p[i].op = op;
                    for z in 0..self.sources {
                        if z == 5 && !self.unit {
                            continue;
                        }
                        p[i].src = z;
                        self.label(p, i + 1, mask, visit)
                    }
                }
            }
        }
    }
    fn enumerate(&mut self, n: usize, visit: &mut impl FnMut(&mut Self, &[Step])) {
        for mask in 0usize..1 << n {
            for mut code in 0..(n + 1).pow(n as u32 + mask.count_ones()) {
                let mut p = vec![Step::default(); n];
                let mut reached = 1;
                let mut exits = false;
                let mut valid = true;
                let mut reach = [0usize; 3];
                for i in 0..n {
                    if i >= reached {
                        valid = false;
                        break;
                    }
                    for b in 0..=mask >> i & 1 {
                        let t = code % (n + 1);
                        code /= n + 1;
                        p[i].next[b] = t;
                        if t == n {
                            exits = true
                        } else {
                            if t > reached {
                                valid = false
                            }
                            if t == reached {
                                reached += 1
                            }
                            reach[i] |= 1 << t;
                        }
                    }
                }
                if !valid || !exits {
                    continue;
                }
                for k in 0..n {
                    for j in 0..n {
                        if reach[j] >> k & 1 != 0 {
                            reach[j] |= reach[k]
                        }
                    }
                }
                if !self.cycles && (0..n).any(|i| reach[i] >> i & 1 != 0) {
                    continue;
                }
                self.stats.graphs += 1;
                self.label(&mut p, 0, mask, visit);
            }
        }
    }
}
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}
fn save(path: &Path, p: &[Step], s: &Search, seed: i64, parent: Option<&str>) -> Result<String> {
    let mut file = None;
    let mut parents = vec![];
    let mut store = if let Some(pin) = parent {
        let f = Repository::open(path, Durability::Device)?;
        let st = f.load(Verify::Now)?;
        let revision = reopen(&st, pin)?.commit();
        if f.head("transition")? != Some(revision) {
            return Err("stale parent".into());
        }
        parents.push(revision);
        file = Some(f);
        st
    } else {
        if path.exists() {
            return Err("existing model".into());
        }
        Store::new()
    };
    let base = if parent.is_some() { 10 } else { 0 };
    let mut settings = vec![("fuel", Value::Uint(s.fuel as Id))];
    if seed != 0 {
        settings.push(("seed", Value::Int(seed)))
    }

    let mut edits = vec![Edit::PutNode(
        base + p.len() as Id + 1,
        Body::new("halt", base + p.len() as Id + 1, &settings)?,
    )];
    for (i, a) in p.iter().enumerate() {
        let id = base + i as Id + 1;
        edits.push(Edit::PutNode(
            id,
            Body::new(
                OPS[a.op],
                id,
                &[
                    ("dst", Value::Uint(a.dst as Id)),
                    ("src", Value::Uint(a.src as Id)),
                ],
            )?,
        ));
        let mut row = vec![];
        for b in 0..=usize::from(a.op == 0) {
            let eid = 2 * id + b as Id;
            row.push(EdgeDecl {
                id: eid,
                target: base + a.next[b] as Id + 1,
                port: 0,
                weight: 1.,
                body: Body::new("successor", eid, &[])?,
            });
        }
        if a.op == 4 {
            row.push(EdgeDecl {
                id: 2 * id + 1,
                target: 1,
                port: 0,
                weight: 1.,
                body: Body::new("callee", 2 * id + 1, &[])?,
            });
        }
        edits.push(Edit::SetRow(id, row));
    }
    for (i, &[x, y, z]) in s.lessons.iter().enumerate() {
        let id = 100 + base * 100 + i as Id;
        edits.push(Edit::PutNode(
            id,
            Body::new(
                if s.indirect { "outer_lesson" } else { "lesson" },
                id,
                &[
                    ("x", Value::Int(x)),
                    ("y", Value::Int(y)),
                    ("target", Value::Int(z)),
                ],
            )?,
        ));
    }
    let c = commit(&store, &parents, &edits)?;
    let pin = hex(c.clone().admit(&mut store)?);
    let mut f = match file {
        Some(f) => f,
        None => Repository::create(path, Durability::Device)?,
    };
    f.publish("transition", &c, &[])?;
    Ok(pin)
}
fn load(g: &Graph<'_>, base: Id) -> Result<(Program, usize, i64)> {
    load_at(g, base, 1)
}
fn load_at(g: &Graph<'_>, base: Id, callee: Id) -> Result<(Program, usize, i64)> {
    let mut p = vec![];
    for id in base + 1..=base + 4 {
        let node = g.get(id)?.record;
        if node.label == "halt" {
            if let Some(Value::Uint(fuel @ 1..=256)) = node.get("fuel") {
                if !p.is_empty()
                    && p.iter()
                        .all(|s: &Step| s.next.iter().all(|&t| t <= p.len()))
                {
                    let seed = match node.get("seed") {
                        None => 0,
                        Some(Value::Int(1)) => 1,
                        _ => return Err("initial register".into()),
                    };
                    return Ok((p, fuel as usize, seed));
                }
            }
            return Err("invalid exit".into());
        }
        let op = OPS
            .iter()
            .position(|&name| name == node.label)
            .ok_or("opcode")?;
        let (Some(Value::Uint(dst @ 0..=2)), Some(Value::Uint(src @ 0..=8))) =
            (node.get("dst"), node.get("src"))
        else {
            return Err("operands".into());
        };
        let mut next = [0; 2];
        let row = g.row(id)?;
        if row.uses().len() != 1 + usize::from(op == 0 || op == 4) {
            return Err("arity".into());
        }
        for (b, e) in row.uses().iter().enumerate() {
            if op == 4 && b == 1 {
                if base == 0 || callee == 0 || e.target != callee {
                    return Err("callee".into());
                }
                continue;
            }
            next[b] = e.target.checked_sub(base + 1).ok_or("edge")? as usize;
        }
        p.push(Step {
            op,
            dst: dst as usize,
            src: src as usize,
            next,
        });
    }
    Err("no exit".into())
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Inline {
        query: inline::Query,
    },
    Hierarchy {
        query: hierarchy::Query,
    },
    Study {
        query: invention::Study,
    },
    Fit {
        lessons: Vec<[i64; 3]>,
        pool: Vec<[i64; 2]>,
        fuel: usize,
        cycles: bool,
        unit: bool,
        #[serde(default)]
        flags: bool,
        parent: Option<String>,
        #[serde(default)]
        both_seeds: bool,
        size: usize,
        commit: bool,
    },
    Read {
        pin: String,
        inputs: Vec<[i64; 2]>,
        cut: Option<[usize; 2]>,
        limit: Option<usize>,
    },
}
fn process(path: &Path, r: Request) -> Result<J> {
    match r {
        Request::Inline { query } => inline::process(path, query),
        Request::Hierarchy { query } => hierarchy::process(path, query),
        Request::Study { query } => invention::process(path, query),
        Request::Fit {
            lessons,
            pool,
            fuel,
            cycles,
            unit,
            flags,
            parent,
            both_seeds,
            size,
            commit,
        } => {
            if !(1..=3).contains(&size)
                || !(1..=256).contains(&fuel)
                || !(1..=128).contains(&lessons.len())
                || !(1..=256).contains(&pool.len())
            {
                return Err("bounds".into());
            }
            if both_seeds && !unit {
                return Err("seed unavailable".into());
            }
            let prior = if let Some(pin) = parent.as_ref() {
                let f = Repository::open(path, Durability::Device)?;
                let st = f.load(Verify::Now)?;
                let g = reopen(&st, pin)?;
                if g.nodes()?.iter().any(|n| n.id == 11) {
                    return Err("two levels only".into());
                }
                Some(load(&g, 0)?)
            } else {
                None
            };
            let mut s = Search {
                prior,
                lessons,
                pool,
                fuel,
                cycles,
                sources: if flags { 9 } else { 6 },
                unit,
                ..Default::default()
            };
            for seed in 0..=i64::from(both_seeds) {
                s.seed = seed;
                for n in 1..=size {
                    s.enumerate(n, &mut Search::test)
                }
            }
            let mut result = json!({"ok":true,"stats":s.stats,"signatures":s.groups.len(),"ops":&OPS[..4+usize::from(parent.is_some())],"parent":parent});
            if s.groups.len() > 1 {
                let mut best = 0;
                for (i, point) in s.pool.iter().enumerate() {
                    let mut counts = BTreeMap::new();
                    let mut pairs = 0u64;
                    for (n, signature) in s.groups.keys().enumerate() {
                        let same = counts.entry(signature[i]).or_insert(0u64);
                        pairs += n as u64 - *same;
                        *same += 1;
                    }
                    if pairs > best {
                        result["next"] = json!(point);
                        result["pairs"] = json!(pairs);
                        best = pairs;
                    }
                }
            }
            if s.groups.len() == 1 {
                let (v, p, seed) = s.groups.values().next().unwrap();
                result["program"] = json!(p);
                result["seed"] = json!(seed);
                result["pool_visits"] = json!(v);
                if commit {
                    result["pin"] = json!(save(path, p, &s, *seed, parent.as_deref())?)
                }
            } else if commit {
                return Err("no unique total signature".into());
            }
            Ok(result)
        }
        Request::Read {
            pin,
            inputs,
            cut,
            limit,
        } => {
            let r = Repository::open(path, Durability::Device)?;
            let store = r.load(Verify::Now)?;
            let g = reopen(&store, &pin)?;
            let second = g.nodes()?.iter().any(|n| n.id == 11);
            let prior = if second { Some(load(&g, 0)?) } else { None };
            let (p, max, seed) = load(&g, if second { 10 } else { 0 })?;
            if let Some([i, b]) = cut {
                if i >= p.len() || b > usize::from(p[i].op == 0) {
                    return Err("unknown edge".into());
                }
            }
            let fuel = limit.unwrap_or(max);
            if fuel > max || inputs.len() > 4096 {
                return Err("bounds".into());
            }
            let mut trace = vec![];
            let answers = inputs
                .iter()
                .enumerate()
                .map(|(i, &pt)| {
                    run(
                        &p,
                        prior.as_ref(),
                        seed,
                        pt,
                        fuel,
                        cut,
                        (i == 0).then_some(&mut trace),
                    )
                })
                .collect::<Vec<_>>();
            // Preserve the original INVENT-002 first-trace contract.
            trace.retain(J::is_array);
            Ok(
                json!({"ok":true,"pin":pin,"content":hex(g.state()),"program":p,"seed":seed,"answers":answers,"first_trace":trace}),
            )
        }
    }
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1).ok_or("transition PATH")?;
    for line in io::stdin().lock().lines() {
        let ans = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            ans.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
