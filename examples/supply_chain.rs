//! Buyers sign a second supplier when a delivery fails, which adds to the graph.
//! Weeks later one failure turns out to be a reporting mistake. Correct it, and
//! the contract that followed from it was never signed.
//!
//! cargo run --example supply_chain --features compute
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Evolution, Evolve, Operations, Options},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use support::{finish, Outcome};

const PRODUCTS: u64 = 100;
const DAYS: u64 = 30;
/// Sold every day, and what the first supplier normally delivers.
const DEMAND: f64 = 10.0;
/// Delivered daily by a second supplier.
const BACKUP: f64 = 4.0;
const OPENING_STOCK: f64 = 50.0;

/// Each product owns a block of occurrences with one place per role.
const BLOCK: Id = 10;
const FIRST: Id = 0;
const SECOND: Id = 1;
const STOCK: Id = 2;
const BUYER: Id = 3;
fn at(product: u64, role: Id) -> Id {
    product * BLOCK + role
}

const SUPPLIER: &str = "Supplier";
const WAREHOUSE: &str = "Warehouse";
const BUYS: &str = "Buyer";
const UNITS: &str = "units";
const DELIVERS: &str = "DELIVERS";
const YESTERDAY: &str = "YESTERDAY";

/// What a buyer has done about a failed delivery.
const NOTHING: f64 = 0.0;
const SIGNS: f64 = 1.0;
const SIGNED: f64 = 2.0;

const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

struct Chain;
impl Operations for Chain {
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
    fn run(&self, call: Call<'_, f64>) -> Result<f64, String> {
        let units = match call.node.record.get(UNITS) {
            Some(Value::Float(units)) => units,
            _ => 0.0,
        };
        let sum = |role: &str| -> f64 {
            let inputs = call.inputs.iter().filter(|i| i.edge.record.label == role);
            inputs.filter_map(|i| i.value()).sum()
        };
        match call.node.record.label {
            SUPPLIER => Ok(call.observed.copied().unwrap_or(units)),
            // Before the first day there is only the opening stock.
            WAREHOUSE => {
                let is_first = call
                    .inputs
                    .iter()
                    .all(|i| i.edge.record.label != YESTERDAY || i.value().is_none());
                let opening = if is_first { units } else { sum(YESTERDAY) };
                Ok(opening + sum(DELIVERS) - DEMAND)
            }
            BUYS if sum(YESTERDAY) != NOTHING => Ok(SIGNED),
            BUYS if sum(DELIVERS) < DEMAND => Ok(SIGNS),
            BUYS => Ok(NOTHING),
            label => Err(format!("unknown operation {label}")),
        }
    }
}
impl Evolve for Chain {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == BUYS
    }
    /// From tomorrow on the warehouse also receives from the second supplier.
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let product = node.id / BLOCK;
        let contract = uses(product, SECOND, at(product, SECOND), DELIVERS);
        let contract = contract.ok().filter(|_| *value == SIGNS);
        let insert = |edge| Edit::InsertEdge(at(product, STOCK), 0, edge);
        contract.map(insert).into_iter().collect()
    }
}
/// A use whose ID is one of ten that belong to the product.
fn uses(product: u64, slot: Id, target: Id, role: &str) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id: at(product, slot),
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(role, 1, &[])?,
    })
}
fn chain() -> Result<Vec<Edit>, GraphError> {
    let mut edits = vec![];
    for product in 1..=PRODUCTS {
        let nodes = [
            (FIRST, SUPPLIER, DEMAND),
            (SECOND, SUPPLIER, BACKUP),
            (STOCK, WAREHOUSE, OPENING_STOCK),
            (BUYER, BUYS, 0.0),
        ];
        for (role, label, units) in nodes {
            let body = Body::new(label, 1, &[(UNITS, Value::Float(units))])?;
            edits.push(Edit::PutNode(at(product, role), body));
        }
        // Slot 1 is kept for the contract with the second supplier.
        for (slot, role) in [(2, STOCK), (4, BUYER)] {
            let from = at(product, role);
            let row = vec![
                uses(product, slot, at(product, FIRST), DELIVERS)?,
                uses(product, slot + 1, from, YESTERDAY)?,
            ];
            edits.push(Edit::SetRow(from, row));
        }
    }
    Ok(edits)
}
/// A delivery that was not the usual one.
#[derive(Clone, Copy)]
struct Report {
    day: u64,
    product: u64,
    units: f64,
}
const fn report(day: u64, product: u64, units: f64) -> Report {
    Report {
        day,
        product,
        units,
    }
}
const REPORTED: [Report; 3] = [report(3, 7, 0.0), report(3, 42, 0.0), report(12, 99, 0.0)];
/// The second report was wrong. Twelve units did arrive.
const TRUTH: [Report; 3] = [REPORTED[0], report(3, 42, 12.0), REPORTED[2]];
const FIXED: Report = TRUTH[1];

struct Month {
    store: Store<'static>,
    evolution: Evolution<Chain>,
    ran: usize,
}
fn month(reports: &[Report]) -> Outcome<Month> {
    let mut store = Store::new();
    let first = commit(&store, &[], &chain()?)?.admit(&mut store)?;
    let mut evolution = Evolution::new(Chain, &Graph::open(&store, first)?, LIMITS)?;
    let mut ran = 0;
    for day in 0..DAYS {
        let today = reports.iter().filter(|report| report.day == day);
        let values = today.map(|report| (at(report.product, FIRST), report.units));
        ran += evolution.observe(&mut store, values)?.trace.ran();
    }
    Ok(Month {
        store,
        evolution,
        ran,
    })
}
impl Month {
    fn stock(&self, product: u64) -> Option<f64> {
        let session = self.evolution.session();
        session.value(DAYS - 1, at(product, STOCK)).copied()
    }
    fn suppliers(&self, product: u64) -> Outcome<usize> {
        let graph = Graph::open(&self.store, self.evolution.session().revision())?;
        let row = graph.row(at(product, STOCK))?;
        let uses = row.uses().iter();
        Ok(uses.filter(|e| e.record.label == DELIVERS).count())
    }
    fn show(&self, when: &str) -> Outcome<()> {
        let product = FIXED.product;
        let stock = self.stock(product).ok_or("no stock was computed")?;
        let suppliers = self.suppliers(product)?;
        println!("{when}: product {product} has {suppliers} supplier(s) and {stock} in stock");
        Ok(())
    }
}
fn run() -> Outcome<()> {
    let mut month = month(&REPORTED)?;
    month.show("as reported")?;
    assert_eq!(month.suppliers(FIXED.product)?, 2);

    let supplier = at(FIXED.product, FIRST);
    let evolution = &mut month.evolution;
    let fixed = evolution.intervene(&mut month.store, FIXED.day, supplier, Some(FIXED.units))?;
    month.show("corrected")?;
    assert_eq!(month.suppliers(FIXED.product)?, 1);

    // Whoever knew the truth all along ends with the same graph.
    let truth = self::month(&TRUTH)?;
    let (ours, theirs) = (month.evolution.session(), truth.evolution.session());
    assert_eq!(ours.revision(), theirs.revision());
    for product in 1..=PRODUCTS {
        assert_eq!(month.stock(product), truth.stock(product));
    }
    println!(
        "the correction ran {} operations, a month from scratch {}",
        fixed.trace.ran(),
        truth.ran
    );
    Ok(())
}
fn main() {
    finish(run());
}
