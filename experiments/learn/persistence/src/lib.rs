//! Discrete temporal qualification. A request contains no later payoff.
use knotrail::{ordered2::*, Id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub type R<T> = Result<T, Box<dyn std::error::Error>>;
pub const MODEL: Id = 1;
pub const WIN: i64 = 4;
pub const LOSS: i64 = 8;
pub fn utility(a: i64, t: i64) -> i64 {
    if a == 0 {
        0
    } else if a == t {
        WIN
    } else {
        -LOSS
    }
}
#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub first: i64,
    pub second: i64,
    pub price: i64,
    pub target: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub rows: Vec<Sample>,
}
pub fn validate(groups: &[Group]) -> R<()> {
    let mut ids = std::collections::BTreeSet::new();
    if groups.is_empty() || groups.len() > 1024 {
        return Err("group count".into());
    }
    for g in groups {
        if g.id.starts_with('/')
            || g.id.is_empty()
            || !ids.insert(&g.id)
            || g.rows.is_empty()
            || g.rows.len() > 128
        {
            return Err("group identity or length".into());
        }
        for s in &g.rows {
            if [s.first, s.second, s.target]
                .iter()
                .any(|x| !matches!(*x, -1 | 1))
                || !(0..=1000).contains(&s.price)
            {
                return Err("invalid sign or fee".into());
            }
        }
    }
    Ok(())
}
// Current sign is always a coordinate. Additional coordinates describe the
// previous primary history. Offset 1 denotes the most recent preceding sample.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Program(pub i64, pub i64, pub i64);
impl Program {
    fn features(self, h: &[i64]) -> [i64; 3] {
        let Self(op, w, k) = self;
        let x = h[h.len() - 1];
        let p = &h[..h.len() - 1];
        let window = &p[p.len().saturating_sub(w as usize)..];
        let old = |n: i64| p.len().checked_sub(n as usize).map_or(0, |i| p[i]);
        let a = match op {
            0 => 0,
            1 => old(w),
            2 => window.iter().sum::<i64>().signum(),
            3 => window.windows(2).filter(|v| v[0] != v[1]).count() as i64,
            4 => window.iter().rev().take_while(|&&v| v == x).count() as i64,
            5 => window.iter().sum(),
            _ => unreachable!(),
        };
        [x, a, if k == 0 { 0 } else { old(k) }]
    }
}
pub fn programs() -> Vec<Program> {
    let mut p = vec![Program(0, 0, 0)];
    for op in 1..=5 {
        for w in 1..=8 {
            for k in 0..=6 {
                if op == 1 && k >= w {
                    continue;
                }
                p.push(Program(op, w, k))
            }
        }
    }
    p
}
#[derive(Clone, Copy, Default, Debug)]
struct Cell([i64; 4]);
fn best(n: i64, p: i64) -> (i64, i64) {
    let pos = WIN * p - LOSS * n;
    let neg = WIN * n - LOSS * p;
    if pos > 0 {
        (1, pos)
    } else if neg > 0 {
        (-1, neg)
    } else {
        (0, 0)
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Quote {
    pub features: [i64; 3],
    pub support: i64,
    pub first_action: i64,
    pub second_negative: i64,
    pub second_positive: i64,
    pub improvement_sum: i64,
    pub price: i64,
    pub buy: bool,
}
impl Quote {
    pub fn answer(&self, paid: Option<i64>) -> R<i64> {
        match (self.buy, paid) {
            (true, Some(1)) => Ok(self.second_positive),
            (true, Some(-1)) => Ok(self.second_negative),
            (false, None) => Ok(self.first_action),
            _ => Err("receipt and prior purchase disagree".into()),
        }
    }
    fn action(&self, sign: i64) -> i64 {
        if sign < 0 {
            self.second_negative
        } else {
            self.second_positive
        }
    }
}
impl Cell {
    fn quote(self, key: [i64; 3], price: i64) -> Quote {
        let [nn, np, pn, pp] = self.0;
        let support = nn + np + pn + pp;
        let (a, u) = best(nn + pn, np + pp);
        let (b, v) = best(nn, np);
        let (c, w) = best(pn, pp);
        let improvement_sum = v + w - u;
        Quote {
            features: key,
            support,
            first_action: a,
            second_negative: b,
            second_positive: c,
            improvement_sum,
            price,
            buy: improvement_sum > price * support,
        }
    }
}
#[derive(Debug)]
pub struct Model {
    pub op: Program,
    cells: BTreeMap<[i64; 3], Cell>,
}
fn train(op: Program, groups: &[Group]) -> Model {
    let mut cells = BTreeMap::new();
    for group in groups {
        let mut h = vec![];
        for e in &group.rows {
            h.push(e.first);
            let key = op.features(&h);
            let i = (e.second > 0) as usize * 2 + (e.target > 0) as usize;
            cells.entry(key).or_insert(Cell::default()).0[i] += 1;
        }
    }
    Model { op, cells }
}
impl Model {
    pub fn quote(&self, history: &[i64], price: i64) -> R<Quote> {
        if history.is_empty()
            || history.len() > 128
            || history.iter().any(|&x| !matches!(x, -1 | 1))
            || !(0..=1000).contains(&price)
        {
            return Err("invalid history or fee".into());
        }
        let key = self.op.features(history);
        Ok(self
            .cells
            .get(&key)
            .copied()
            .unwrap_or_default()
            .quote(key, price))
    }
    pub fn compare(&self, h: &[i64], price: i64, second: i64, check: bool) -> R<i64> {
        let q = self.quote(h, price)?;
        if !matches!(second, 1 | -1) {
            return Err("sign".into());
        }
        Ok(if check {
            q.action(second)
        } else {
            q.first_action
        })
    }
    fn assess(&self, groups: &[Group]) -> R<i64> {
        let mut score = 0;
        for group in groups {
            let mut h = vec![];
            for r in &group.rows {
                h.push(r.first);
                let q = self.quote(&h, r.price)?;
                score += utility(q.answer(q.buy.then_some(r.second))?, r.target)
                    - if q.buy { r.price } else { 0 };
            }
        }
        Ok(score)
    }
}
pub struct Selection {
    pub model: Model,
    pub scores: Vec<(Program, i64)>,
}
pub fn fit(training: &[Group], check: &[Group]) -> R<Selection> {
    validate(training)?;
    validate(check)?;
    if training
        .iter()
        .any(|a| check.iter().any(|b| owner(a) == owner(b)))
    {
        return Err("overlap".into());
    }
    let mut winner = None;
    let mut scores = vec![];
    let mut best = i64::MIN;
    for op in programs() {
        let m = train(op, training);
        let value = m.assess(check)?;
        scores.push((op, value));
        if value > best {
            best = value;
            winner = Some(m)
        }
    }
    Ok(Selection {
        model: winner.ok_or("empty")?,
        scores,
    })
}
fn int(r: Record<'_>, key: &str) -> R<i64> {
    if let Some(Value::Int(i)) = r.get(key) {
        Ok(i)
    } else {
        Err("property".into())
    }
}
fn attrs(id: Id, tag: &str, props: &[(&str, i64)]) -> R<Edit> {
    let v = props
        .iter()
        .map(|&(k, x)| (k, Value::Int(x)))
        .collect::<Vec<_>>();
    Ok(Edit::PutNode(id, Body::new(tag, id, &v)?))
}
fn row(id: Id, refs: &[(Id, &str)]) -> R<Edit> {
    let e = refs
        .iter()
        .enumerate()
        .map(|(i, &(target, role))| -> R<EdgeDecl> {
            let id = id * 4096 + i as Id;
            Ok(EdgeDecl {
                id,
                target,
                port: 0,
                weight: 1.,
                body: Body::new(role, id, &[])?,
            })
        })
        .collect::<R<_>>()?;
    Ok(Edit::SetRow(id, e))
}
pub fn evidence(training: &[Group], check: &[Group]) -> R<Vec<Edit>> {
    validate(training)?;
    validate(check)?;
    let mut e = vec![];
    let mut next = 10_000;
    for (id, groups) in [(2, training), (3, check)] {
        let mut origins = vec![];
        e.push(attrs(id, "Population", &[])?);
        for g in groups {
            let n = next;
            next += 1;
            e.push(Edit::PutNode(
                n,
                Body::new("Group", n, &[("id", Value::Text(&g.id))])?,
            ));
            origins.push((n, "Group"));
            let mut samples = vec![];
            for s in &g.rows {
                let x = next;
                next += 1;
                samples.push((x, "Observation"));
                e.push(attrs(
                    x,
                    "Assessment",
                    &[
                        ("first", s.first),
                        ("second", s.second),
                        ("price", s.price),
                        ("target", s.target),
                    ],
                )?)
            }
            e.push(row(n, &samples)?)
        }
        e.push(row(id, &origins)?)
    }
    Ok(e)
}
pub fn groups(g: &Graph, id: Id) -> R<Vec<Group>> {
    g.row(id)?
        .uses()
        .iter()
        .map(|u| -> R<Group> {
            let Some(Value::Text(key)) = g.get(u.target)?.record.get("id") else {
                return Err("origin".into());
            };
            let mut rows = vec![];
            for x in g.row(u.target)?.uses() {
                let r = g.get(x.target)?.record;
                rows.push(Sample {
                    first: int(r, "first")?,
                    second: int(r, "second")?,
                    price: int(r, "price")?,
                    target: int(r, "target")?,
                })
            }
            Ok(Group {
                id: key.into(),
                rows,
            })
        })
        .collect()
}
pub fn model_edits(s: &Selection) -> R<Vec<Edit>> {
    let Program(op, w, k) = s.model.op;
    let mut e = vec![attrs(
        MODEL,
        "TemporalPolicy",
        &[
            ("operation", op),
            ("window", w),
            ("lag", k),
            ("win", WIN),
            ("loss", LOSS),
        ],
    )?];
    let mut refs = vec![(2, "Fit"), (3, "Select")];
    for (i, (p, v)) in s.scores.iter().enumerate() {
        let n = 100 + i as Id;
        e.push(attrs(
            n,
            "Offer",
            &[
                ("operation", p.0),
                ("window", p.1),
                ("lag", p.2),
                ("score", *v),
            ],
        )?);
        refs.push((n, "Offer"))
    }
    for (i, (&[x, a, b], c)) in s.model.cells.iter().enumerate() {
        let n = 1000 + i as Id;
        let [nn, np, pn, pp] = c.0;
        e.push(attrs(
            n,
            "Cell",
            &[
                ("x", x),
                ("a", a),
                ("b", b),
                ("nn", nn),
                ("np", np),
                ("pn", pn),
                ("pp", pp),
            ],
        )?);
        refs.push((n, "Cell"))
    }
    e.push(row(MODEL, &refs)?);
    Ok(e)
}
pub fn open(g: &Graph) -> R<Model> {
    let r = g.get(MODEL)?.record;
    let op = Program(int(r, "operation")?, int(r, "window")?, int(r, "lag")?);
    if !programs().contains(&op) || int(r, "win")? != WIN || int(r, "loss")? != LOSS {
        return Err("unsupported program".into());
    }
    let mut cells = BTreeMap::new();
    for u in g.row(MODEL)?.uses() {
        if u.record.label != "Cell" {
            continue;
        }
        let r = g.get(u.target)?.record;
        let k = [int(r, "x")?, int(r, "a")?, int(r, "b")?];
        let c = Cell([int(r, "nn")?, int(r, "np")?, int(r, "pn")?, int(r, "pp")?]);
        if c.0.iter().any(|n| !(0..=131072).contains(n)) || cells.insert(k, c).is_some() {
            return Err("invalid cell".into());
        }
    }
    Ok(Model { op, cells })
}

pub fn owner(g: &Group) -> &str {
    g.id.split('/').next().unwrap()
}
