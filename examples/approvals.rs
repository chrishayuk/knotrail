//! An order that waits. It needs a price and two of three approvals, which arrive
//! on different days and across a restart. Then one approval is withdrawn.
//!
//! cargo run --example approvals --features compute,sqlite
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{
        Call, Codec, Dependence, Operations, Options, Read, Session, Sessions, Status, Wait,
    },
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Store,
        Value,
    },
    pin, Error as GraphError, Id, Pin,
};
use std::{env, fs, path::Path, process, sync::Arc};
use support::{finish, Outcome};

const PRICE: Id = 1;
const APPROVALS: [Id; 3] = [2, 3, 4];
const APPROVED: Id = 5;
const TOTAL: Id = 6;
const PAYMENT: Id = 7;
const NAMES: [&str; 7] = [
    "price", "Ada", "Grace", "Edsger", "approval", "total", "payment",
];

/// Known from the day it is supplied.
const FACT: &str = "Fact";
const ENOUGH: &str = "Enough";
const PRODUCT: &str = "Product";
const NEEDED: &str = "needed";
const READS: &str = "READS";
/// May still be missing when its reader goes ahead.
const MAYBE: &str = "MAYBE";
/// What a fact was yesterday.
const YESTERDAY: &str = "YESTERDAY";

const QUANTITY: f64 = 12.0;
const YES: f64 = 1.0;
const SAVED: &str = "order";
const LIMITS: Options = Options {
    operations: 1_000,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

struct Office;
impl Office {
    fn arrived(call: &Call<'_, f64>) -> usize {
        call.inputs.iter().filter(|i| i.value().is_some()).count()
    }
}
impl Operations for Office {
    type Value = f64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    /// Safe here because a value is everything a reader could see.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label != READS
    }
    /// A product waits for its inputs without a word here.
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let arrived = Self::arrived(call);
        let needed = match call.node.record.get(NEEDED) {
            Some(Value::Uint(needed)) => needed as usize,
            _ => 0,
        };
        let is_missing = |read: &Read<'_, f64>| matches!(read, Read::Pending);
        Ok(match call.node.record.label {
            FACT if call.observed.is_none() && arrived == 0 => vec![Wait::Observation],
            ENOUGH if arrived < needed => {
                let missing = call.inputs.iter().filter(|i| is_missing(&i.read()));
                missing.map(|i| Wait::Use(i.edge.id)).collect()
            }
            _ => vec![],
        })
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, String> {
        let mut values = call
            .inputs
            .iter()
            .filter_map(|i| Some(i.edge.weight * i.value()?));
        match call.node.record.label {
            FACT => {
                let fact = call.observed.copied().or_else(|| values.next());
                fact.ok_or("no fact".into())
            }
            ENOUGH => Ok(YES),
            PRODUCT => Ok(values.product()),
            label => Err(format!("unknown operation {label}")),
        }
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        pin(b"binary64, little endian")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_le_bytes(bytes.try_into().ok()?))
    }
}

fn order() -> Result<Vec<Edit>, GraphError> {
    let mut last = 0;
    let mut read = |target, role, weight| {
        last += 1;
        Ok::<_, GraphError>(EdgeDecl {
            id: last,
            target,
            port: 0,
            weight,
            body: Body::new(role, 1, &[])?,
        })
    };
    let mut rows = vec![];
    for fact in [PRICE].into_iter().chain(APPROVALS) {
        rows.push((fact, FACT, 0, vec![read(fact, YESTERDAY, 1.0)?]));
    }
    let mut approvals = vec![];
    for approval in APPROVALS {
        approvals.push(read(approval, MAYBE, 1.0)?);
    }
    rows.push((APPROVED, ENOUGH, 2, approvals));
    rows.push((TOTAL, PRODUCT, 0, vec![read(PRICE, READS, QUANTITY)?]));
    let payment = vec![read(TOTAL, READS, 1.0)?, read(APPROVED, READS, 1.0)?];
    rows.push((PAYMENT, PRODUCT, 0, payment));
    let mut edits = vec![];
    for (id, label, needed, row) in rows {
        let body = Body::new(label, 1, &[(NEEDED, Value::Uint(needed))])?;
        edits.extend([Edit::PutNode(id, body), Edit::SetRow(id, row)]);
    }
    Ok(edits)
}
/// Say where the payment stands, and return it if it can be made.
fn show(order: &Session<Office>, graph: &Graph<'_>, news: &str) -> Outcome<Option<f64>> {
    let today = order.ticks() - 1;
    let name = |(_, id): &(u64, Id)| NAMES[(id - 1) as usize];
    match order.status(today, PAYMENT).ok_or("not computed")? {
        Status::Value(amount) => {
            println!("{news}: pay {amount}");
            Ok(Some(*amount))
        }
        Status::Pending(_) => {
            let blockers = order.blockers(graph, today, PAYMENT)?;
            let names: Vec<_> = blockers.iter().map(name).collect();
            println!("{news}: waiting for {}", names.join(", "));
            Ok(None)
        }
        Status::Lost => Err("not here yet".into()),
    }
}
fn run(dir: &Path) -> Outcome<()> {
    let [ada, grace, edsger] = APPROVALS;
    let mut store = Store::new();
    let first = commit(&store, &[], &order()?)?;
    let file = dir.join("order");
    let mut repo = Repository::create(&file, Durability::Device)?;
    repo.publish("main", &first, &[])?;
    let tip = first.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;

    let mut order = Session::new(Office, &graph, LIMITS)?;
    order.observe(&graph, [(ada, YES)])?;
    assert_eq!(show(&order, &graph, "Ada approves")?, None);

    Sessions::of(&mut repo, Bits, 1 << 20)?.save(&mut repo, SAVED, &mut order)?;
    drop((order, repo));
    let mut repo = Repository::open(&file, Durability::Device)?;
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 20)?);
    let opened = sessions.open(&repo, SAVED, Office, &store, LIMITS)?;
    let mut order = opened.ok_or("nothing was saved")?;
    order.settle(&graph)?;
    order.change_options(|o| o.evaluation = Default::default());
    assert_eq!(show(&order, &graph, "after a restart")?, None);

    order.observe(&graph, [(PRICE, 2.5)])?;
    assert_eq!(show(&order, &graph, "the price arrives")?, None);
    order.observe(&graph, [(grace, YES)])?;
    let agreed = order.ticks() - 1;
    assert_eq!(show(&order, &graph, "Grace approves")?, Some(30.0));

    order.withdraw(&graph, agreed, grace)?;
    assert_eq!(show(&order, &graph, "Grace withdraws")?, None);
    order.observe(&graph, [(edsger, YES)])?;
    assert_eq!(show(&order, &graph, "Edsger approves")?, Some(30.0));
    order.intervene(&graph, 1, PRICE, Some(3.0))?;
    assert_eq!(show(&order, &graph, "the price is corrected")?, Some(36.0));
    Ok(())
}
fn main() {
    let dir = env::temp_dir().join(format!("knotrail-approvals-{}", process::id()));
    finish((|| {
        fs::create_dir(&dir)?;
        let outcome = run(&dir);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
