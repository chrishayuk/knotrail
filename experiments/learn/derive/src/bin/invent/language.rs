//! Typed executable terms. No product or power primitive.
use super::*;
use knotrail::compute::{Call, Operations, Options, Session};
use std::sync::Arc;
#[derive(Debug, Clone)]
pub struct Expr(pub String, pub Vec<Arc<Expr>>);
pub type Term = Arc<Expr>;
pub fn node(op: &str, args: Vec<Term>) -> Term {
    Arc::new(Expr(op.to_owned(), args))
}
pub fn leaf(op: &str) -> Term {
    node(op, vec![])
}
impl Expr {
    pub fn display(&self) -> String {
        if self.1.is_empty() {
            return self.0.clone();
        }
        format!(
            "{}({})",
            self.0,
            self.1
                .iter()
                .map(|v| v.display())
                .collect::<Vec<_>>()
                .join(",")
        )
    }
    pub fn eval(&self, x: i64, y: i64, fuel: &mut u32) -> Option<i64> {
        self.run([x, y, 0, 0], fuel)
    }
    fn run(&self, env: [i64; 4], fuel: &mut u32) -> Option<i64> {
        *fuel = fuel.checked_sub(1)?;
        let child = |i: usize, f: &mut u32| self.1.get(i)?.run(env, f);
        match self.0.as_str() {
            "x" => Some(env[0]),
            "y" => Some(env[1]),
            "acc" => Some(env[2]),
            "i" => Some(env[3]),
            "n0" => Some(0),
            "n1" => Some(1),
            "n2" => Some(2),
            "n3" => Some(3),
            "add" => child(0, fuel)?.checked_add(child(1, fuel)?),
            "sub" => child(0, fuel)?.checked_sub(child(1, fuel)?),
            "eq" => Some(i64::from(child(0, fuel)? == child(1, fuel)?)),
            "if" => child(if child(0, fuel)? != 0 { 1 } else { 2 }, fuel),
            "repeat" => {
                let count = child(0, fuel)?;
                if !(0..=128).contains(&count) {
                    return None;
                }
                let mut value = child(1, fuel)?;
                for i in 0..count {
                    value = self.1[2].run([env[0], env[1], value, i], fuel)?;
                }
                Some(value)
            }
            "apply" => self.1[2].eval(child(0, fuel)?, child(1, fuel)?, fuel),
            _ => None,
        }
    }
}
pub fn execute(t: &Term, x: i64, y: i64) -> (Option<i64>, u32) {
    let mut fuel = 100_000;
    let v = t.eval(x, y, &mut fuel);
    (v, 100_000 - fuel)
}
struct Compile(Option<Id>);
impl Operations for Compile {
    type Value = Term;
    type Error = &'static str;
    fn version(&self) -> Pin {
        knotrail::pin(b"INVENT-001/1 signed checked, 128 repetitions, 100000 visits")
    }
    fn identity(&self, t: &Term) -> Pin {
        knotrail::pin(t.display().as_bytes())
    }
    fn run(&self, c: Call<'_, Term>) -> std::result::Result<Term, Self::Error> {
        let args = c
            .inputs
            .iter()
            .map(|x| x.value().cloned().ok_or("missing input"))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let op = c.node.record.label;
        let arity = match op {
            "x" | "y" | "acc" | "i" | "n0" | "n1" | "n2" | "n3" | "observation" => 0,
            "eq" | "add" | "sub" => 2,
            "if" | "apply" | "repeat" => 3,
            "definition" => 1,
            _ => return Err("unknown op"),
        };
        if args.len() != arity {
            return Err("wrong arity");
        }
        if op == "definition" {
            if self.0 == Some(c.node.id) {
                return Ok(leaf("blocked"));
            }
            return Ok(args[0].clone());
        }
        Ok(node(op, args))
    }
}
pub fn library(g: &Graph<'_>) -> Result<Vec<Entry>> {
    let mut session =
        Session::new(Compile(None), g, Options::DEFAULT).map_err(|e| format!("{e:?}"))?;
    session.observe(g, []).map_err(|e| format!("{e:?}"))?;
    let mut entries = vec![];
    for n in g.nodes()? {
        if n.record.label != "definition" {
            continue;
        }
        if n.id != entries.len() as Id + 1 {
            return Err("bad definition sequence".into());
        }
        let term = session.value(0, n.id).ok_or("missing definition")?.clone();
        let Some(Value::Bool(promoted)) = n.record.get("promoted") else {
            return Err("missing eligibility".into());
        };
        let Some(Value::Uint(support)) = n.record.get("support") else {
            return Err("missing count".into());
        };
        let mut evidence = vec![];
        for i in 0..support {
            let o = g.get(lesson_id(n.id, i))?.record;
            let (Some(Value::Int(x)), Some(Value::Int(y)), Some(Value::Int(z))) =
                (o.get("x"), o.get("y"), o.get("target"))
            else {
                return Err("bad observation".into());
            };
            if execute(&term, x, y).0 != Some(z) {
                return Err("failed cold requalification".into());
            }
            evidence.push([x, y, z]);
        }
        entries.push(Entry {
            term,
            promoted,
            evidence,
        });
    }
    Ok(entries)
}
pub struct Entry {
    pub term: Term,
    pub promoted: bool,
    pub evidence: Vec<[i64; 3]>,
}
pub fn definition(id: Id, support: Id, promoted: bool) -> Result<Edit> {
    Ok(Edit::PutNode(
        id,
        Body::new(
            "definition",
            id,
            &[
                ("promoted", Value::Bool(promoted)),
                ("support", Value::Uint(support)),
            ],
        )?,
    ))
}
fn lesson_id(id: Id, i: Id) -> Id {
    1_000_000 + id * 10_000 + i
}
fn links(id: Id, inputs: Vec<Id>) -> Result<Edit> {
    let uses = inputs
        .into_iter()
        .enumerate()
        .map(|(port, target)| {
            let eid = 4 * id + port as Id;
            Ok(EdgeDecl {
                id: eid,
                target,
                port: 0,
                weight: 1.,
                body: Body::new("operand", eid, &[])?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Edit::SetRow(id, uses))
}
fn emit(t: &Term, lib: &[Entry], next: &mut Id, out: &mut Vec<Edit>) -> Result<Id> {
    let mut inputs = vec![];
    for (i, child) in t.1.iter().enumerate() {
        inputs.push(if t.0 == "apply" && i == 2 {
            lib.iter()
                .position(|e| Arc::ptr_eq(&e.term, child))
                .ok_or("unregistered dependency")? as Id
                + 1
        } else {
            emit(child, lib, next, out)?
        });
    }
    let id = *next;
    *next += 1;
    out.push(Edit::PutNode(id, Body::new(&t.0, id, &[])?));
    if !inputs.is_empty() {
        out.push(links(id, inputs)?)
    }
    Ok(id)
}
pub fn acquire(t: &Term, lib: &[Entry], examples: &[[i64; 3]]) -> Result<Vec<Edit>> {
    let id = lib.len() as Id + 1;
    if id > 32 {
        return Err("library full".into());
    }
    let mut edits = vec![];
    let mut next = id * 1000;
    let root = emit(t, lib, &mut next, &mut edits)?;
    edits.push(definition(id, examples.len() as Id, false)?);
    edits.push(links(id, vec![root])?);
    for (i, &[x, y, z]) in examples.iter().enumerate() {
        let eid = lesson_id(id, i as Id);
        edits.push(Edit::PutNode(
            eid,
            Body::new(
                "observation",
                eid,
                &[
                    ("x", Value::Int(x)),
                    ("y", Value::Int(y)),
                    ("target", Value::Int(z)),
                ],
            )?,
        ));
    }
    Ok(edits)
}

/// Diagnostic compilation after the intact library has been checked.
#[allow(dead_code)]
pub fn interrupt(g: &Graph<'_>, id: Id, count: usize) -> Result<Vec<Term>> {
    if id == 0 || id > count as Id {
        return Err("cut".into());
    }
    let mut session =
        Session::new(Compile(Some(id)), g, Options::DEFAULT).map_err(|e| format!("{e:?}"))?;
    session.observe(g, []).map_err(|e| format!("{e:?}"))?;
    (1..=count as Id)
        .map(|n| session.value(0, n).cloned().ok_or_else(|| "missing".into()))
        .collect()
}
