//! Research only. No environment rules or positional templates in the search.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    path::Path,
};
type Token = [i64; 3];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    facts: Vec<Token>,
    key: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    prefix: bool,
    #[serde(default)]
    finalists: Vec<Plan>,
    #[serde(default)]
    parent: String,
    fit: Vec<(Observation, bool)>,
    review: Vec<(Observation, bool)>,
    extra: Vec<(Observation, bool)>,
    source: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
enum Op {
    Read,
    Add,
    Subtract,
    Multiply,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Expr {
    op: Op,
    arg: usize,
}
type Plan = [Expr; 2];
fn library() -> Vec<Plan> {
    let mut v = vec![Expr {
        op: Op::Read,
        arg: 0,
    }];
    for op in [Op::Add, Op::Subtract, Op::Multiply] {
        for arg in 0..4 {
            v.push(Expr { op, arg })
        }
    }
    v.iter()
        .flat_map(|&x| v.iter().map(move |&y| [x, y]))
        .collect()
}
fn render(o: &Observation, p: Plan) -> Vec<Token> {
    let mut a = [o.key, 0, 0, 0];
    for t in &o.facts {
        for j in 0..3 {
            a[j + 1] += i64::from(t[j] == o.key);
        }
    }
    o.facts
        .iter()
        .map(|t| {
            let mut z = *t;
            for j in 0..2 {
                let k = a[p[j].arg];
                z[j] = match p[j].op {
                    Op::Read => z[j],
                    Op::Add => z[j] + k,
                    Op::Subtract => z[j] - k,
                    Op::Multiply => z[j] * k,
                }
            }
            z
        })
        .collect()
}
#[derive(Default, Serialize)]
struct Cost {
    attempts: usize,
    blocks: usize,
    capped: bool,
}
#[derive(Serialize, Clone)]
struct Rule {
    tests: Vec<Token>,
    support: usize,
    witness: usize,
}
struct Query {
    bank: Vec<(Token, Vec<u64>)>,
    bad: Vec<u64>,
    min: usize,
    cap: usize,
    out: Vec<Rule>,
    work: Cost,
}
impl Query {
    fn search(&mut self, used: &mut Vec<Token>, mask: &[u64], start: usize, rem: usize) {
        let mut next = vec![0; mask.len()];
        'column: for j in start..self.bank.len() + 1 - rem {
            if self.work.attempts >= self.cap {
                self.work.capped = true;
                return;
            }
            self.work.attempts += 1;
            let mut n = 0;
            for (i, &m) in mask.iter().enumerate() {
                let v = self.bank[j].1[i] & m;
                if rem == 1 && v & self.bad[i] != 0 {
                    self.work.blocks += i + 1;
                    continue 'column;
                }
                next[i] = v;
                n += v.count_ones() as usize;
            }
            self.work.blocks += mask.len();
            if n < self.min {
                continue;
            }
            used.push(self.bank[j].0);
            if rem > 1 {
                self.search(used, &next, j + 1, rem - 1)
            } else if !self
                .out
                .iter()
                .any(|r| r.tests.len() < used.len() && r.tests.iter().all(|t| used.contains(t)))
            {
                let (i, v) = next.iter().enumerate().find(|(_, v)| **v != 0).unwrap();
                self.out.push(Rule {
                    tests: used.clone(),
                    support: n,
                    witness: i * 64 + v.trailing_zeros() as usize,
                })
            }
            used.pop();
        }
    }
}
fn mine(
    rows: &[(Observation, bool)],
    plan: Plan,
    full: bool,
    deep: bool,
) -> (Vec<Rule>, Vec<Cost>, usize) {
    let (min, width, cap, max) = if full {
        (32, 320, 2_000_000, 128)
    } else {
        (12, 128, 160_000, 64)
    };
    let blocks = rows.len().div_ceil(64);
    let mut bad = vec![0; blocks];
    let mut columns = HashMap::new();
    for (i, (o, y)) in rows.iter().enumerate() {
        let m = 1u64 << (i % 64);
        if !y {
            bad[i / 64] |= m
        }
        for t in render(o, plan) {
            columns.entry(t).or_insert_with(|| vec![0; blocks])[i / 64] |= m
        }
    }
    let mut ranked = vec![];
    for (t, b) in columns {
        let n: usize = b.iter().map(|v| v.count_ones() as usize).sum();
        if n < min {
            continue;
        }
        let positive: usize = b
            .iter()
            .zip(&bad)
            .map(|(v, k)| (v & !k).count_ones() as usize)
            .sum();
        ranked.push((std::cmp::Reverse((positive * 1_000_000 / (n + 4), n)), t, b));
    }
    ranked.sort_unstable();
    let bank = ranked
        .into_iter()
        .take(width)
        .map(|(_, t, b)| (t, b))
        .collect();
    let mut q = Query {
        bank,
        bad,
        min,
        cap,
        out: vec![],
        work: Cost::default(),
    };
    let mut work = vec![];
    for k in 1..=4.min(q.bank.len()) {
        if deep && k <= 3 {
            q.cap = 6_000_000
        } else {
            q.cap = cap
        }
        q.search(&mut vec![], &vec![u64::MAX; blocks], 0, k);
        work.push(std::mem::take(&mut q.work));
    }
    q.out
        .sort_by_key(|r| (r.tests.len(), std::cmp::Reverse(r.support), r.tests.clone()));
    q.out.truncate(max);
    (q.out, work, q.bank.len())
}
#[derive(Serialize)]
struct Trial {
    stop: usize,
    plan: Plan,
    matched: i64,
    errors: i64,
    utility: i64,
    counts: Vec<Cost>,
    channels: usize,
    proposals: usize,
    tests: usize,
}
fn choose(x: &Input) -> (Plan, Vec<Trial>) {
    let mut all = vec![];
    let deep = !x.finalists.is_empty();
    let programs = if deep { x.finalists.clone() } else { library() };
    for plan in programs {
        assert!(library().contains(&plan));
        let (rules, counts, channels) = mine(&x.fit, plan, deep, deep);
        let (mut matched, mut errors, mut tests) = (0, 0, 0);
        let mut bins = vec![(0i64, 0i64); rules.len()];
        for (o, y) in &x.review {
            let facts = render(o, plan);
            if let Some(j) = rules.iter().position(|r| {
                r.tests.iter().all(|t| {
                    tests += 1;
                    facts.contains(t)
                })
            }) {
                if *y {
                    bins[j].0 += 1
                } else {
                    bins[j].1 += 1
                }
            }
        }
        let (mut stop, mut hit, mut miss) = (0, 0, 0);
        for (j, (a, b)) in bins.into_iter().enumerate() {
            hit += a;
            miss += b;
            if !x.prefix || hit - 8 * miss > matched - 8 * errors {
                matched = hit;
                errors = miss;
                stop = j + 1;
            }
        }
        all.push(Trial {
            stop,
            plan,
            matched,
            errors,
            utility: matched - 8 * errors,
            counts,
            channels,
            proposals: rules.len(),
            tests,
        });
    }
    let j = all
        .iter()
        .enumerate()
        .min_by_key(|(i, t)| {
            (
                -t.utility,
                t.plan.iter().filter(|e| e.op != Op::Read).count(),
                *i,
            )
        })
        .unwrap()
        .0;
    (all[j].plan, all)
}
const BR: &str = "representation/lab";
struct Writer {
    e: Vec<Edit>,
    n: Id,
}
impl Writer {
    fn node(&mut self, k: &str, properties: &[(&str, i64)], links: &[(Id, &str)]) -> R<Id> {
        self.n += 1;
        self.e.push(attrs(self.n, k, properties)?);
        if !links.is_empty() {
            self.e.push(row(self.n, links)?)
        }
        Ok(self.n)
    }
    fn text(&mut self, k: &str, text: &str) -> R<Id> {
        self.n += 1;
        self.e.push(Edit::PutNode(
            self.n,
            Body::new(k, self.n, &[("pin", Value::Text(text))])?,
        ));
        Ok(self.n)
    }
}
fn train(db: &Path, mut input: Input) -> R<()> {
    let (p, trials) = choose(&input);
    let mut w = Writer { n: 10, e: vec![] };
    let source = w.text("Training", &input.source)?;
    let key = w.node("Key", &[], &[])?;
    let args = [
        key,
        w.node("CountEqual", &[("field", 0)], &[(key, "To")])?,
        w.node("CountEqual", &[("field", 1)], &[(key, "To")])?,
        w.node("CountEqual", &[("field", 2)], &[(key, "To")])?,
    ];
    let mut programs = BTreeMap::new();
    let mut attempts = vec![];
    let mut chosen = 0;
    for t in &trials {
        let mut uses = vec![(source, "Evidence")];
        for (field, &expr) in t.plan.iter().enumerate() {
            let k = (field, expr);
            let id = if let Some(id) = programs.get(&k) {
                *id
            } else {
                let a = w.node("Field", &[("index", field as i64)], &[])?;
                let id = if expr.op == Op::Read {
                    a
                } else {
                    w.node(
                        &format!("{:?}", expr.op),
                        &[],
                        &[(a, "Left"), (args[expr.arg], "Right")],
                    )?
                };
                programs.insert(k, id);
                id
            };
            uses.push((id, if field == 0 { "First" } else { "Second" }));
        }
        let id = w.node(
            "Trial",
            &[
                ("matched", t.matched),
                ("errors", t.errors),
                ("utility", t.utility),
                ("stop", t.stop as i64),
                ("prefix", input.prefix as i64),
                ("attempts", t.counts.iter().map(|c| c.attempts as i64).sum()),
            ],
            &uses,
        )?;
        if t.plan == p {
            chosen = id
        }
        attempts.push((id, "Compared"));
    }
    let deep = !input.finalists.is_empty();
    if deep {
        attempts.push((w.text("Parent", &input.parent)?, "ShortlistFrom"))
    } else {
        input.fit.append(&mut input.review);
    }
    input.fit.append(&mut input.extra);
    let (rules, work, channels) = mine(&input.fit, p, true, deep);
    attempts.push((chosen, "Selected"));
    let mut terms = BTreeMap::new();
    for (i, r) in rules.iter().enumerate() {
        let mut req = vec![(chosen, "Under")];
        for &t in &r.tests {
            let id = if let Some(&id) = terms.get(&t) {
                id
            } else {
                let id = w.node(
                    "Equal",
                    &[("first", t[0]), ("second", t[1]), ("category", t[2])],
                    &[],
                )?;
                terms.insert(t, id);
                id
            };
            req.push((id, "Requires"));
        }
        let id = w.node(
            "Clause",
            &[
                ("index", i as i64),
                ("support", r.support as i64),
                ("witness", r.witness as i64),
            ],
            &req,
        )?;
        attempts.push((id, "Proposed"))
    }
    w.e.push(attrs(
        1,
        "Study",
        &[("deploy", 0), ("promote", 0), ("penalty", 8)],
    )?);
    w.e.push(row(1, &attempts)?);
    let mut repo = Repository::create(db, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let c = commit(&s, &[], &w.e)?;
    let pin = repo.publish(BR, &c, &[])?;
    println!(
        "{}",
        json!({"pin":hex(pin),"trials":trials,"plan":p,"work":work,"channels":channels,"n":rules.len(),"nodes":w.n-9})
    );
    Ok(())
}
fn read_expr(g: &Graph, id: Id, field: i64) -> R<Expr> {
    let op = match g.get(id)?.record.label {
        "Field" => Op::Read,
        "Add" => Op::Add,
        "Multiply" => Op::Multiply,
        "Subtract" => Op::Subtract,
        _ => return Err("operator".into()),
    };
    let mut arg = 0;
    let mut source = id;
    if op != Op::Read {
        source = link(g, id, "Left")?;
        let a = link(g, id, "Right")?;
        let t = g.get(a)?.record;
        if t.label == "CountEqual" {
            assert_eq!(g.get(link(g, a, "To")?)?.record.label, "Key");
            arg = usize::try_from(int(t, "field")? + 1)?;
            assert!((1..4).contains(&arg));
        } else {
            assert_eq!(t.label, "Key")
        }
    }
    let f = g.get(source)?.record;
    assert_eq!(f.label, "Field");
    assert_eq!(int(f, "index")?, field);
    Ok(Expr { op, arg })
}
fn refs(g: &Graph, id: Id, role: &str) -> R<Vec<Id>> {
    Ok(g.row(id)?
        .uses()
        .iter()
        .filter(|e| e.record.label == role)
        .map(|e| e.target)
        .collect())
}
fn run(db: &Path, mode: &str) -> R<()> {
    let mut repo = Repository::open(db, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let h = repo.head(BR)?.ok_or("head")?;
    let g = Graph::open(&s, h)?;
    assert_eq!(int(g.get(1)?.record, "deploy")?, 0);
    let u = link(&g, 1, "Selected")?;
    let plan = [
        read_expr(&g, link(&g, u, "First")?, 0)?,
        read_expr(&g, link(&g, u, "Second")?, 1)?,
    ];
    let mut rules = vec![];
    let ids = refs(&g, 1, "Proposed")?;
    for &id in &ids {
        assert_eq!(link(&g, id, "Under")?, u);
        let c = g.get(id)?.record;
        let mut tests = vec![];
        for q in refs(&g, id, "Requires")? {
            let t = g.get(q)?.record;
            tests.push([int(t, "first")?, int(t, "second")?, int(t, "category")?]);
        }
        rules.push(Rule {
            tests,
            support: int(c, "support")? as usize,
            witness: int(c, "witness")? as usize,
        });
    }
    if mode == "inspect" {
        println!(
            "{}",
            json!({"pin":hex(h),"plan":plan,"selected":u,"ids":ids,"rules":rules})
        );
        return Ok(());
    }
    if mode == "qualify" {
        #[derive(Deserialize)]
        struct Check {
            pin: String,
            checker: String,
            scope: String,
            accepted: BTreeSet<usize>,
        }
        let q: Check = serde_json::from_reader(io::stdin())?;
        if q.pin != hex(h) || !g.parents()?.is_empty() || q.accepted.iter().any(|i| *i >= ids.len())
        {
            return Err("stale assessment".into());
        }
        let mut w = Writer {
            n: 20000,
            e: vec![],
        };
        let mut links = vec![
            (1, "Original"),
            (w.text("Verifier", &q.checker)?, "CheckedBy"),
            (w.text("Scope", &q.scope)?, "Under"),
        ];
        for (i, &id) in ids.iter().enumerate() {
            links.push((
                id,
                if q.accepted.contains(&i) {
                    "StudyOnly"
                } else {
                    "Withheld"
                },
            ))
        }
        w.e.push(attrs(2, "Assessment", &[("deploy", 0), ("promote", 0)])?);
        w.e.push(row(2, &links)?);
        let c = commit(&s, &[h], &w.e)?;
        let pin = repo.publish(BR, &c, &[])?;
        println!("{}", json!(hex(pin)));
        return Ok(());
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Probe {
        pin: String,
        rows: Vec<Observation>,
    }
    let data: Probe = serde_json::from_reader(io::stdin())?;
    if data.pin != hex(h) {
        return Err("wrong revision".into());
    }
    let accepted = refs(&g, 2, "StudyOnly")?;
    let mut tests = 0usize;
    let result = data
        .rows
        .iter()
        .map(|o| {
            let t = render(o, plan);
            rules
                .iter()
                .enumerate()
                .find(|(i, r)| {
                    accepted.contains(&ids[*i])
                        && r.tests.iter().all(|v| {
                            tests += 1;
                            t.contains(v)
                        })
                })
                .map(|(i, _)| i)
        })
        .collect::<Vec<_>>();
    println!("{}", json!({"answers":result,"tests":tests}));
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let db = Path::new(&a[2]);
    match &*a[1] {
        "fit" => train(db, serde_json::from_reader(io::stdin())?),
        "inspect" | "qualify" | "run" => run(db, &a[1]),
        _ => Err("mode".into()),
    }
}
