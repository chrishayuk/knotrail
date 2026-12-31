//! Bounded counterfactual policy induction. No game, arithmetic or word features are privileged.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
const BR: &str = "strategy/research";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fit {
    x: Vec<Vec<i64>>,      // predecision attributes only
    y: Vec<Vec<[i64; 2]>>, // score and forbidden-loss flag per possible plan
    actions: Vec<Vec<J>>,
    depth: usize,
    origins: Vec<i64>,
    receipt: String,
    sources: Vec<String>,
}
#[derive(Serialize)]
enum Tree {
    Plan(Vec<J>),
    Test(usize, i64, Box<Tree>, Box<Tree>),
}
type Totals = Vec<[i64; 2]>;
fn best(a: &Totals) -> (i64, usize) {
    a.iter()
        .enumerate()
        .filter(|(_, z)| z[1] == 0)
        .map(|(i, z)| (z[0], std::cmp::Reverse(i)))
        .max()
        .map(|(s, i)| (s, i.0))
        .expect("feasible control")
}
#[derive(Serialize, Default)]
struct Work {
    cells: usize,
    splits: usize,
    leaves: usize,
}
fn learn(f: &Fit, rows: &[usize], depth: usize, w: &mut Work) -> Tree {
    let mut sum = vec![[0, 0]; f.actions.len()];
    for &r in rows {
        for (t, v) in sum.iter_mut().zip(&f.y[r]) {
            t[0] += v[0];
            t[1] += v[1];
            w.cells += 1
        }
    }
    let (mut opt, k) = best(&sum);
    let mut chosen = None;
    if depth > 0 {
        for j in 0..f.x[0].len() {
            let mut groups = BTreeMap::new();
            for &r in rows {
                let s = groups
                    .entry(f.x[r][j])
                    .or_insert_with(|| vec![[0, 0]; sum.len()]);
                for (t, v) in s.iter_mut().zip(&f.y[r]) {
                    t[0] += v[0];
                    t[1] += v[1];
                    w.cells += 1
                }
            }
            if groups.len() < 2 {
                continue;
            }
            for (level, left) in groups {
                let right: Totals = sum
                    .iter()
                    .zip(&left)
                    .map(|(t, l)| [t[0] - l[0], t[1] - l[1]])
                    .collect();
                w.splits += 1;
                let score = best(&left).0 + best(&right).0;
                if score > opt {
                    opt = score;
                    chosen = Some((j, level))
                }
            }
        }
    }
    if let Some((j, v)) = chosen {
        let (a, b): (Vec<_>, Vec<_>) = rows.iter().copied().partition(|&r| f.x[r][j] == v);
        Tree::Test(
            j,
            v,
            Box::new(learn(f, &a, depth - 1, w)),
            Box::new(learn(f, &b, depth - 1, w)),
        )
    } else {
        w.leaves += 1;
        Tree::Plan(f.actions[k].clone())
    }
}
struct Builder {
    next: Id,
    edits: Vec<Edit>,
    terms: BTreeMap<String, Id>,
}
impl Builder {
    fn put(&mut self, label: &str, p: &[(&str, i64)]) -> R<Id> {
        self.next += 1;
        self.edits.push(attrs(self.next, label, p)?);
        Ok(self.next)
    }
    // Identical terms share their target. Each ordered use has a separate edge.
    fn expr(&mut self, x: &J) -> R<Id> {
        let name = x.to_string();
        if let Some(&i) = self.terms.get(&name) {
            return Ok(i);
        }
        let id = if let Some(k) = x.as_i64() {
            self.put("Offer", &[("index", k)])?
        } else if let Some(arg) = x.as_str() {
            let i = "abcd".find(arg).ok_or("port")?;
            self.put("Input", &[("index", i as i64)])?
        } else {
            let t = match x[0].as_str() {
                Some("*") => "Multiply",
                Some("+") => "Add",
                _ => return Err("term".into()),
            };
            let id = self.put(t, &[])?;
            let a = self.expr(&x[1])?;
            let b = self.expr(&x[2])?;
            self.edits.push(row(id, &[(a, "Left"), (b, "Right")])?);
            id
        };
        self.terms.insert(name, id);
        Ok(id)
    }
    fn store(&mut self, t: &Tree) -> R<Id> {
        match t {
            Tree::Plan(items) => {
                let id = self.put("FirstDefined", &[])?;
                let mut refs = vec![];
                for item in items {
                    refs.push((self.expr(item)?, "Try"))
                }
                if !refs.is_empty() {
                    self.edits.push(row(id, &refs)?)
                }
                Ok(id)
            }
            Tree::Test(k, v, left, right) => {
                let id = self.put("Equals", &[("attribute", *k as i64), ("level", *v)])?;
                let a = self.store(left)?;
                let b = self.store(right)?;
                self.edits.push(row(id, &[(a, "Yes"), (b, "No")])?);
                Ok(id)
            }
        }
    }
}
fn expr(g: &Graph, k: Id, depth: usize) -> R<J> {
    if depth > 18 {
        return Err("cycle".into());
    }
    let node = g.get(k)?.record;
    Ok(match node.label {
        "Input" => json!(["a", "b", "c", "d"][int(node, "index")? as usize]),
        "Offer" => json!(int(node, "index")?),
        "Multiply" | "Add" => json!([
            if node.label == "Add" { "+" } else { "*" },
            expr(g, link(g, k, "Left")?, depth + 1)?,
            expr(g, link(g, k, "Right")?, depth + 1)?
        ]),
        _ => return Err("term".into()),
    })
}
fn load(g: &Graph, id: Id, depth: usize) -> R<Tree> {
    if depth > 4 {
        return Err("depth".into());
    }
    let n = g.get(id)?.record;
    match n.label {
        "Equals" => Ok(Tree::Test(
            int(n, "attribute")? as usize,
            int(n, "level")?,
            Box::new(load(g, link(g, id, "Yes")?, depth + 1)?),
            Box::new(load(g, link(g, id, "No")?, depth + 1)?),
        )),
        "FirstDefined" => {
            let mut a = vec![];
            for e in g.row(id)?.uses() {
                if e.record.label != "Try" {
                    return Err("port".into());
                }
                a.push(expr(g, e.target, 0)?)
            }
            Ok(Tree::Plan(a))
        }
        _ => Err("node".into()),
    }
}
fn decide<'a>(t: &'a Tree, x: &[i64], checks: &mut usize) -> &'a Vec<J> {
    match t {
        Tree::Plan(a) => a,
        Tree::Test(j, v, l, r) => {
            *checks += 1;
            decide(if x[*j] == *v { l } else { r }, x, checks)
        }
    }
}
fn main() -> R<()> {
    let a: Vec<String> = std::env::args().collect();
    let db = Path::new(&a[2]);
    if a[1] == "fit" {
        let f: Fit = serde_json::from_reader(io::stdin())?;
        assert!(
            !f.x.is_empty()
                && f.depth <= 4
                && f.x.len() == f.y.len()
                && f.x.len() == f.origins.len()
        );
        assert!(f.y.iter().all(|r| r.len() == f.actions.len()
            && r[0][1] == 0
            && r.iter().all(|v| v[1] == 1 || v[1] == 0)));
        assert!(f.x.iter().all(|r| r.len() == f.x[0].len()));
        let mut w = Work::default();
        let t = learn(&f, &(0..f.x.len()).collect::<Vec<_>>(), f.depth, &mut w);
        let off = if a.len() == 4 { 100000 } else { 0 };
        let mut b = Builder {
            next: off + 2,
            edits: vec![],
            terms: BTreeMap::new(),
        };
        let root = b.store(&t)?;
        b.edits.push(attrs(
            off + 1,
            "ResearchPolicy",
            &[
                ("execute", 0),
                ("promote", 0),
                ("width", f.x[0].len() as i64),
            ],
        )?);
        b.edits.push(Edit::PutNode(
            off + 2,
            Body::new(
                "Training",
                off + 2,
                &[
                    ("receipt", Value::Text(&f.receipt)),
                    ("depth", Value::Int(f.depth as i64)),
                    ("rows", Value::Int(f.x.len() as i64)),
                ],
            )?,
        ));
        let mut sources = vec![];
        for id in f.origins.iter().collect::<BTreeSet<_>>() {
            sources.push((b.put("Origin", &[("index", *id)])?, "Evidence"))
        }
        for value in &f.sources {
            b.next += 1;
            let id = b.next;
            b.edits.push(Edit::PutNode(
                id,
                Body::new("SourceReference", id, &[("value", Value::Text(value))])?,
            ));
            sources.push((id, "InputScope"));
        }
        b.edits.push(row(off + 2, &sources)?);
        let mut refs = vec![(root, "Decision"), (off + 2, "SelectedFrom")];
        let mut repo = if db.exists() {
            Repository::open(db, Durability::Device)?
        } else {
            Repository::create(db, Durability::Device)?
        };
        let parents: Vec<_> = repo.head(BR)?.into_iter().collect();
        let s = repo.load(Verify::Now)?;
        if let Some(&prior) = parents.first() {
            if a.get(3) != Some(&hex(prior)) {
                return Err("stale predecessor".into());
            }
            if !Graph::open(&s, prior)?.parents()?.is_empty() {
                return Err("two revisions only".into());
            }
            refs.push((1, "Reconsiders"));
        } else if off != 0 {
            return Err("missing predecessor".into());
        }
        assert!(b.next - off < 100000);
        b.edits.push(row(off + 1, &refs)?);
        let c = commit(&s, &parents, &b.edits)?;
        let pin = repo.publish(BR, &c, &[])?;
        println!(
            "{}",
            json!({"tree":t,"pin":hex(pin),"nodes":b.next-off,"work":w})
        );
    } else {
        let repo = Repository::open(db, Durability::Device)?;
        let s = repo.load(Verify::Now)?;
        let head = repo.head(BR)?.ok_or("no head")?;
        let pin = if a[1] == "history" {
            Graph::open(&s, head)?.parents()?[0]
        } else {
            head
        };
        if hex(pin) != a[3] {
            return Err("stale".into());
        }
        let g = Graph::open(&s, pin)?;
        let id = if g.parents()?.is_empty() { 1 } else { 100001 };
        let n = g.get(id)?.record;
        assert_eq!((int(n, "execute")?, int(n, "promote")?), (0, 0));
        let tr = link(&g, id, "SelectedFrom")?;
        let Some(Value::Text(receipt)) = g.get(tr)?.record.get("receipt") else {
            return Err("no receipt".into());
        };
        let mut sources = vec![];
        let mut origins = vec![];
        for edge in g.row(tr)?.uses() {
            let node = g.get(edge.target)?.record;
            match edge.record.label {
                "Evidence" => origins.push(int(node, "index")?),
                "InputScope" => {
                    if let Some(Value::Text(v)) = node.get("value") {
                        sources.push(v.to_owned())
                    } else {
                        return Err("source".into());
                    }
                }
                _ => return Err("role".into()),
            }
        }
        let t = load(&g, link(&g, id, "Decision")?, 0)?;
        let x: Vec<Vec<i64>> = serde_json::from_reader(io::stdin())?;
        assert!(x
            .iter()
            .all(|r| r.len() == int(n, "width").unwrap() as usize));
        let mut checks = 0;
        let plans: Vec<_> = x.iter().map(|r| decide(&t, r, &mut checks)).collect();
        println!(
            "{}",
            json!({"tree":t,"plans":plans,"tests":checks,"sources":sources,"origins":origins,"receipt":receipt})
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_forbidden_loss_overrides_reward() {
        assert_eq!(best(&vec![[0, 0], [5000, 1], [4, 0]]), (4, 2));
    }
    #[test]
    fn prefer_earlier_when_tied() {
        assert_eq!(best(&vec![[1, 0], [1, 0]]), (1, 0));
    }
    #[test]
    fn identity_is_excluded_from_splits() {
        let mut data = Fit {
            x: vec![vec![1], vec![1]],
            y: vec![vec![[0, 0], [1, 0]], vec![[0, 0], [0, 1]]],
            actions: vec![vec![], vec![json!(9)]],
            depth: 1,
            origins: vec![1, 2],
            receipt: String::new(),
            sources: vec![],
        };
        let model = learn(&data, &[0, 1], 1, &mut Work::default());
        assert!(decide(&model, &[1], &mut 0).is_empty());
        data.x[1][0] = 0;
        let model = learn(&data, &[0, 1], 1, &mut Work::default());
        assert_eq!(decide(&model, &[1], &mut 0), &[json!(9)]);
        assert!(decide(&model, &[0], &mut 0).is_empty());
    }
}
