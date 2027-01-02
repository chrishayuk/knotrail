//! Isolated proof and guard graph. Only native records and references survive.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::{json, Value as J};
use std::{collections::BTreeMap, path::Path};
const BR: &str = "explain/research";
struct Build {
    next: Id,
    edits: Vec<Edit>,
    rows: BTreeMap<Id, Vec<(Id, &'static str)>>,
    vars: BTreeMap<String, Id>,
}
impl Build {
    fn put(&mut self, tag: &str, props: &[(&str, i64)]) -> R<Id> {
        let id = self.next;
        self.next += 1;
        self.edits.push(attrs(id, tag, props)?);
        Ok(id)
    }
    fn edge(&mut self, s: Id, t: Id, k: &'static str) {
        self.rows.entry(s).or_default().push((t, k))
    }
    fn term(&mut self, t: &J) -> R<Id> {
        if let Some(n) = t.as_str() {
            if let Some(&id) = self.vars.get(n) {
                return Ok(id);
            }
            let id = self.next;
            self.next += 1;
            self.edits.push(Edit::PutNode(
                id,
                Body::new("Variable", id, &[("name", Value::Text(n))])?,
            ));
            self.vars.insert(n.to_owned(), id);
            return Ok(id);
        }
        let tag = match t[0].as_str() {
            Some("+") => "Sum",
            Some("*") => "Product",
            _ => return Err("term".into()),
        };
        let id = self.put(tag, &[])?;
        let a = self.term(&t[1])?;
        let b = self.term(&t[2])?;
        self.edge(id, a, "Left");
        self.edge(id, b, "Right");
        Ok(id)
    }
    fn path(&mut self, mut from: Id, p: &J) -> R<()> {
        for v in p.as_array().ok_or("path")? {
            let b = v.as_i64().filter(|&i| i == 0 || i == 1).ok_or("port")?;
            let id = self.put("Address", &[("port", b)])?;
            self.edge(from, id, "Descend");
            from = id;
        }
        Ok(())
    }
}
fn write(path: &Path, first: bool) -> R<()> {
    let input: J = serde_json::from_reader(std::io::stdin())?;
    let mut repo = if first {
        Repository::create(path, Durability::Device)?
    } else {
        Repository::open(path, Durability::Device)?
    };
    let s = repo.load(Verify::Now)?;
    let parents: Vec<_> = repo.head(BR)?.into_iter().collect();
    assert_eq!(parents.len(), usize::from(!first));
    let mut b = Build {
        next: if first { 1 } else { 1001 },
        edits: vec![],
        rows: BTreeMap::new(),
        vars: BTreeMap::new(),
    };
    let root = b.put(
        "Identity",
        &[
            ("generation", if first { 1 } else { 2 }),
            ("execute", 0),
            ("promote", 0),
        ],
    )?;
    let law = &input["law"];
    for (k, port) in [("left", "From"), ("right", "To")] {
        let t = b.term(&law[k])?;
        b.edge(root, t, port);
    }
    if first {
        for v in law["steps"].as_array().ok_or("steps")? {
            let id = b.put("Rewrite", &[("rule", v["rule"].as_i64().ok_or("rule")?)])?;
            b.edge(root, id, "Step");
            b.path(id, &v["path"])?;
        }
        for mode in ["new", "extra"] {
            let guard = b.put("Conjunction", &[("extra", i64::from(mode == "extra"))])?;
            b.edge(root, guard, "StudyGuard");
            for (k, v) in input["guard"][mode]["clause"]
                .as_array()
                .ok_or("clause")?
                .iter()
                .enumerate()
            {
                let val = v.as_i64().ok_or("val")?;
                if val >= 0 {
                    let id = b.put("Equals", &[("field", k as i64), ("value", val)])?;
                    b.edge(guard, id, "Requires");
                }
            }
        }
        assert!(b.next < 1001)
    } else {
        for v in law["paths"].as_array().ok_or("uses")? {
            let id = b.put("Apply", &[])?;
            b.edge(root, id, "Step");
            b.edge(id, 1, "Lemma");
            b.path(id, v)?;
        }
    }
    for (id, refs) in b.rows {
        b.edits.push(row(id, &refs)?)
    }
    let c = commit(&s, &parents, &b.edits)?;
    println!("{}", hex(repo.publish(BR, &c, &[])?));
    Ok(())
}
fn term(g: &Graph, id: Id, depth: usize) -> R<J> {
    if depth > 32 {
        return Err("depth".into());
    }
    let rec = g.get(id)?.record;
    let op = match rec.label {
        "Variable" => {
            return match rec.get("name") {
                Some(Value::Text(n)) => Ok(json!(n)),
                _ => Err("variable".into()),
            }
        }
        "Sum" => "+",
        "Product" => "*",
        _ => return Err("operator".into()),
    };
    Ok(json!([
        op,
        term(g, link(g, id, "Left")?, depth + 1)?,
        term(g, link(g, id, "Right")?, depth + 1)?
    ]))
}
fn children(g: &Graph, id: Id, label: &str) -> R<Vec<Id>> {
    Ok(g.row(id)?
        .uses()
        .iter()
        .filter(|e| e.record.label == label)
        .map(|e| e.target)
        .collect())
}
fn readlaw(g: &Graph, id: Id, cut: bool) -> R<J> {
    if id == 1 && cut {
        return Err("withdrawn lemma".into());
    }
    let node = g.get(id)?.record;
    assert_eq!((int(node, "execute")?, int(node, "promote")?), (0, 0));
    let mut steps = vec![];
    let mut uses = vec![];
    for next in children(g, id, "Step")? {
        let mut addr = vec![];
        let mut at = next;
        while !children(g, at, "Descend")?.is_empty() {
            if addr.len() >= 48 {
                return Err("depth".into());
            }
            at = link(g, at, "Descend")?;
            addr.push(int(g.get(at)?.record, "port")?);
        }
        let op = g.get(next)?.record;
        match op.label {
            "Rewrite" => steps.push(json!({"rule":int(op,"rule")?,"path":addr})),
            "Apply" if id == 1001 => {
                let target = link(g, next, "Lemma")?;
                assert_eq!(target, 1);
                let p = readlaw(g, target, cut)?;
                for r in p["steps"].as_array().ok_or("trace")? {
                    let mut path: Vec<J> = addr.iter().map(|i| json!(i)).collect();
                    path.extend(r["path"].as_array().ok_or("ports")?.iter().cloned());
                    steps.push(json!({"rule":r["rule"],"path":path}));
                }
                uses.push(json!({"id":next,"target":target,"path":addr}));
            }
            _ => return Err("step".into()),
        }
    }
    let mut guards = BTreeMap::new();
    for c in children(g, id, "StudyGuard")? {
        let extra = int(g.get(c)?.record, "extra")? as usize;
        let mut clause = vec![-1; 5 + extra];
        for r in children(g, c, "Requires")? {
            let lit = g.get(r)?.record;
            clause[int(lit, "field")? as usize] = int(lit, "value")?;
        }
        guards.insert(
            if extra == 0 { "new" } else { "extra" },
            json!({"clause":clause}),
        );
    }
    Ok(
        json!({"left":term(g,link(g,id,"From")?,0)?,"right":term(g,link(g,id,"To")?,0)?,"steps":steps,"uses":uses,"guards":guards}),
    )
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let path = Path::new(&a[2]);
    if a[1] == "fit" || a[1] == "append" {
        return write(path, a[1] == "fit");
    }
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let h = repo.head(BR)?.ok_or("head")?;
    let g = Graph::open(&s, h)?;
    let q = if a[1] == "history" {
        g.parents()?[0]
    } else {
        h
    };
    let z = Graph::open(&s, q)?;
    let id = if z.parents()?.is_empty() { 1 } else { 1001 };
    let mut r = readlaw(&z, id, a[1] == "cut")?;
    r["pin"] = json!(hex(q));
    println!("{r}");
    Ok(())
}
