//! Change a computation without changing its answer. A bill needs the total. An
//! audit needs to know how the total came about.
//!
//! cargo run --example audit --features compute
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Outcome as Event, Session, Trace},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use support::{finish, short, Outcome};

const NUMBER: &str = "Number";
const SUM: &str = "Sum";
const AUDIT: &str = "Audit";
const READS: &str = "READS";
const AUDITS: &str = "AUDITS";

const THREE: Id = 1;
const FOUR: Id = 2;
const TOTAL: Id = 3;
const BILL: Id = 4;
const LEDGER: Id = 5;
const PRICE: f64 = 10.0;
const LIMITS: Options = Options {
    operations: 100,
    workers: 1,
    remembered: 1 << 10,
    ..Options::DEFAULT
};

#[derive(Debug)]
enum Answer {
    Number(f64),
    /// Names the whole history of what was audited.
    Record(Pin),
}
struct Office;
impl Operations for Office {
    type Value = Answer;
    type Error = &'static str;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, answer: &Answer) -> Pin {
        match answer {
            Answer::Number(n) => pin(&n.to_bits().to_le_bytes()),
            Answer::Record(record) => pin(record),
        }
    }
    /// A sum needs numbers and does not care where they came from. This is
    /// safe because a number is everything that a sum could read.
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            READS => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn run(&self, call: Call<'_, Answer>) -> Result<Answer, &'static str> {
        let first = call.inputs.first();
        match call.node.record.label {
            NUMBER => Ok(Answer::Number(call.node.id as f64 + 2.0)),
            AUDIT => {
                let history = first.and_then(|input| input.history());
                history.map(Answer::Record).ok_or("nothing to audit")
            }
            _ => {
                let terms = call.inputs.iter().map(|input| match input.value() {
                    Some(Answer::Number(n)) => Ok(input.edge.weight * n),
                    _ => Err("not a number"),
                });
                terms.sum::<Result<f64, _>>().map(Answer::Number)
            }
        }
    }
}
fn reads(id: Id, target: Id, label: &str, weight: f64) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(label, 1, &[])?,
    })
}
fn sheet() -> Result<Vec<Edit>, GraphError> {
    let labels = [NUMBER, NUMBER, SUM, SUM, AUDIT];
    let nodes = (THREE..).zip(labels).map(|(id, label)| {
        let body = Body::new(label, 1, &[])?;
        Ok(Edit::PutNode(id, body))
    });
    let mut edits = nodes.collect::<Result<Vec<_>, GraphError>>()?;
    let operands = vec![reads(1, THREE, READS, 1.0)?, reads(2, FOUR, READS, 1.0)?];
    edits.push(Edit::SetRow(TOTAL, operands));
    edits.push(Edit::SetRow(BILL, vec![reads(3, TOTAL, READS, PRICE)?]));
    edits.push(Edit::SetRow(LEDGER, vec![reads(4, TOTAL, AUDITS, 1.0)?]));
    Ok(edits)
}
fn show(step: &str, session: &Session<Office>, trace: &Trace) {
    println!("{step}");
    let names = ["three", "four", "total", "bill", "audit"];
    for (id, name) in (THREE..).zip(names) {
        let answer = match session.value(0, id) {
            Some(Answer::Number(n)) => n.to_string(),
            Some(Answer::Record(record)) => short(*record),
            None => "none".into(),
        };
        let why = match trace.outcome(0, id) {
            Event::Ran(_) => "ran",
            Event::NewProvenance(_) => "kept, new provenance",
            Event::Unread(_) => "looked away",
            Event::Remembered(_) => "remembered",
            Event::NotExamined => "not examined",
            _ => "kept",
        };
        let provenance = session.provenance(0, id).map(short).unwrap_or_default();
        println!("  {name:<6}{answer:<14}{why:<22}{provenance}");
    }
}
fn demo() -> Outcome<()> {
    let mut store = Store::new();
    let first = commit(&store, &[], &sheet()?)?.admit(&mut store)?;
    // The same two connections in the other order.
    let swapped = vec![reads(2, FOUR, READS, 1.0)?, reads(1, THREE, READS, 1.0)?];
    let swapped = commit(&store, &[first], &[Edit::SetRow(TOTAL, swapped)])?;
    let swapped = swapped.admit(&mut store)?;
    let [old, new] = [Graph::open(&store, first)?, Graph::open(&store, swapped)?];

    let mut session = Session::new(Office, &old, LIMITS)?;
    let trace = session.observe(&old, [])?;
    show("3 + 4", &session, &trace);
    let before = session.provenance(0, BILL);

    let trace = session.revise(&new)?;
    show("4 + 3", &session, &trace);
    assert_eq!((trace.ran(), trace.reused()), (2, 1));
    assert!(matches!(trace.outcome(0, BILL), Event::NewProvenance(_)));
    assert_ne!(session.provenance(0, BILL), before);

    let trace = session.revise(&old)?;
    show("back to 3 + 4", &session, &trace);
    assert_eq!((trace.ran(), session.provenance(0, BILL)), (0, before));
    Ok(())
}
fn main() {
    finish(demo());
}
