//! Append a research branch to the copied proof graph, leaving the old head intact.
//! Independent interpreter for checked machine arithmetic. Proof replay is external.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::{json, Value as J};
use std::{io, path::Path};
const BR: &str = "repair/int8";
fn children(g: &Graph, id: Id, k: &str) -> R<Vec<Id>> {
    Ok(g.row(id)?
        .uses()
        .iter()
        .filter(|e| e.record.label == k)
        .map(|e| e.target)
        .collect())
}
fn put(t: &J, e: &mut Vec<Edit>, next: &mut Id) -> R<Id> {
    if let Some(key) = t.as_str() {
        return Ok(2010
            + ["a", "b", "c", "d"]
                .iter()
                .position(|s| s == &key)
                .ok_or("name")? as Id);
    }
    let id = *next;
    *next += 1;
    let kind = match t[0].as_str() {
        Some("+") => "CheckedAdd",
        Some("*") => "CheckedMul",
        _ => return Err("operator".into()),
    };
    let l = put(&t[1], e, next)?;
    let r = put(&t[2], e, next)?;
    e.push(attrs(id, kind, &[])?);
    e.push(row(id, &[(l, "Left"), (r, "Right")])?);
    Ok(id)
}
fn write(path: &Path, data: J) -> R<()> {
    let mut repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let head = repo.head("explain/research")?.ok_or("parent")?;
    let g = Graph::open(&s, head)?;
    if hex(g.parents()?[0]) != data["lemma"] || repo.head(BR)?.is_some() {
        return Err("pin".into());
    }
    let template = children(&g, 1, "Step")?;
    let mut e = vec![attrs(
        2000,
        "FirstDefinedI8",
        &[("execute", 0), ("promote", 0)],
    )?];
    let pin = data["signed"].as_str().ok_or("signed producer")?;
    e.push(Edit::PutNode(
        2001,
        Body::new(
            "InventDefinition",
            2001,
            &[
                ("revision", Value::Text(pin)),
                ("definition", Value::Int(2)),
            ],
        )?,
    ));
    for k in 0..4 {
        e.push(attrs(2010 + k, "Argument", &[("index", k as i64)])?)
    }
    e.push(row(2012, &[(2001, "ProducedBy")])?);
    let mut arms = vec![];
    let mut next = 2100;
    for (j, arm) in data["arms"].as_array().ok_or("arms")?.iter().enumerate() {
        let id = 2020 + j as Id;
        let mut refs = vec![(put(&arm["term"], &mut e, &mut next)?, "Result")];
        if j == 1 {
            refs.push((1, "DerivedFrom"))
        }
        for (i, step) in arm["trace"].as_array().ok_or("trace")?.iter().enumerate() {
            if step["path"] != json!([]) {
                return Err("only root rewrites in this study".into());
            }
            let r = step["rule"].as_i64().ok_or("rule")?;
            let use_id = if j == 1 {
                let x = *template.get(i).ok_or("prefix")?;
                if int(g.get(x)?.record, "rule")? != r || !children(&g, x, "Descend")?.is_empty() {
                    return Err("source step".into());
                }
                x
            } else {
                next += 1;
                e.push(attrs(next - 1, "Rewrite", &[("rule", r)])?);
                next - 1
            };
            refs.push((use_id, "Step"))
        }
        if j > 0 {
            let witness = arm["counterexample"].as_array().ok_or("counterexample")?;
            let cause = next;
            next += 1;
            e.push(attrs(cause, "FailedInput", &[])?);
            let mut slots = vec![];
            for v in witness {
                e.push(attrs(
                    next,
                    "Operand",
                    &[("value", v.as_i64().ok_or("integer")?)],
                )?);
                slots.push((next, "Slot"));
                next += 1;
            }
            e.push(row(cause, &slots)?);
            refs.push((cause, "MotivatedBy"));
        }
        e.push(attrs(id, "Alternative", &[])?);
        e.push(row(id, &refs)?);
        arms.push((id, "Try"));
    }
    e.push(row(2000, &arms)?);
    assert_eq!(repo.branch(BR, "explain/research")?, head);
    let c = commit(&s, &[head], &e)?;
    println!("{}", hex(repo.publish(BR, &c, &[])?));
    Ok(())
}
enum Ast {
    Arg(usize),
    Op(bool, Box<Ast>, Box<Ast>),
}
impl Ast {
    fn get(g: &Graph, i: Id, depth: u8) -> R<Self> {
        if depth > 16 {
            return Err("depth".into());
        }
        let node = g.get(i)?.record;
        match node.label {
            "Argument" => Ok(Self::Arg(int(node, "index")?.try_into()?)),
            "CheckedAdd" | "CheckedMul" => Ok(Self::Op(
                node.label == "CheckedMul",
                Box::new(Self::get(g, link(g, i, "Left")?, depth + 1)?),
                Box::new(Self::get(g, link(g, i, "Right")?, depth + 1)?),
            )),
            _ => Err("invalid".into()),
        }
    }
    fn term(&self) -> J {
        match self {
            Self::Arg(i) => json!(["a", "b", "c", "d"][*i]),
            Self::Op(m, x, y) => json!([if *m { "*" } else { "+" }, x.term(), y.term()]),
        }
    }
    fn run(&self, args: &[i8; 4], work: &mut usize) -> Option<i8> {
        match self {
            Self::Arg(i) => Some(args[*i]),
            Self::Op(m, x, y) => {
                let a = x.run(args, work)?;
                let b = y.run(args, work)?;
                *work += 1;
                if *m {
                    a.checked_mul(b)
                } else {
                    a.checked_add(b)
                }
            }
        }
    }
}
fn exhaustive(arms: &[Ast]) -> J {
    let mut successes = vec![0u64; arms.len()];
    let mut max_work = 0;
    let mut total = 0u64;
    let mut distribution = [0u64; 32];
    let mut valid = 0u64;
    let mut first = None;
    for a in i8::MIN..=i8::MAX {
        for b in i8::MIN..=i8::MAX {
            for c in [-1i8, 1] {
                for d in i8::MIN..=i8::MAX {
                    let x = [a, b, c, d];
                    let expected =
                        i8::try_from(i32::from(a) * i32::from(b) * (i32::from(c) + i32::from(d)))
                            .ok();
                    valid += u64::from(expected.is_some());
                    let mut work = 0;
                    let mut answer = None;
                    for (j, arm) in arms.iter().enumerate() {
                        answer = arm.run(&x, &mut work);
                        if answer.is_some() {
                            assert_eq!(answer, expected);
                            successes[j] += 1;
                            distribution[work] += 1;
                            break;
                        }
                    }
                    if expected != answer && first.is_none() {
                        first = Some(x)
                    }
                    total += work as u64;
                    max_work = max_work.max(work)
                }
            }
        }
    }
    json!({"first_miss":first,"domain":2*256*256*256,"representable":valid,"first_success":successes,"success_at_cost":distribution,"ops":total,"peak":max_work})
}
fn main() -> R<()> {
    let args: Vec<String> = std::env::args().collect();
    let path = Path::new(&args[2]);
    if args[1] == "write" {
        return write(path, serde_json::from_reader(io::stdin())?);
    }
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let h = repo.head(BR)?.ok_or("missing")?;
    let g = Graph::open(&s, h)?;
    let root = g.get(2000)?.record;
    assert_eq!(root.label, "FirstDefinedI8");
    assert_eq!((int(root, "execute")?, int(root, "promote")?), (0, 0));
    let anchor = g.get(link(&g, 2012, "ProducedBy")?)?.record;
    assert_eq!(int(anchor, "definition")?, 2);
    let Some(Value::Text(pin)) = anchor.get("revision") else {
        return Err("pin".into());
    };
    if pin != args[3] {
        return Err("stale producer".into());
    }
    let mut terms = vec![];
    let mut reports = vec![];
    for (j, id) in children(&g, 2000, "Try")?.into_iter().enumerate() {
        let ast = Ast::get(&g, link(&g, id, "Result")?, 0)?;
        let ids = children(&g, id, "Step")?;
        if j == 1 {
            let law = link(&g, id, "DerivedFrom")?;
            if args[1] == "cut" {
                return Err("missing proof".into());
            }
            assert_eq!(law, 1);
            assert!(children(&g, law, "Step")?.starts_with(&ids));
        }
        let mut trace = vec![];
        for &step in &ids {
            assert!(children(&g, step, "Descend")?.is_empty());
            trace.push(json!({"rule":int(g.get(step)?.record,"rule")?,"path":[]}));
        }
        let mut witness = vec![];
        if j > 0 {
            for v in children(&g, link(&g, id, "MotivatedBy")?, "Slot")? {
                witness.push(int(g.get(v)?.record, "value")?)
            }
        }
        reports.push(json!({"term":ast.term(),"trace":trace,"counterexample":witness}));
        terms.push(ast);
    }
    if args[1] == "batch" {
        let inputs: Vec<[i8; 4]> = serde_json::from_reader(io::stdin())?;
        let mut outputs = vec![];
        for x in inputs {
            let mut cost = 0;
            let mut result = None;
            for arm in &terms {
                result = arm.run(&x, &mut cost);
                if result.is_some() {
                    break;
                }
            }
            outputs.push((result, cost));
        }
        println!("{}", serde_json::to_string(&outputs)?);
        return Ok(());
    }
    if args[1] == "without" {
        let idx: usize = args[4].parse()?;
        if idx >= terms.len() {
            return Err("unknown use".into());
        }
        terms.remove(idx);
    }
    let outcome = if args[1] == "full" || args[1] == "without" {
        exhaustive(&terms)
    } else {
        J::Null
    };
    println!(
        "{}",
        json!({"pin":hex(h),"producer":pin,"arms":reports,"check":outcome})
    );
    Ok(())
}
