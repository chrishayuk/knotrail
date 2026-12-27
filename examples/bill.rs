//! The first program of the getting started guide, word for word.
//!
//! cargo run --example bill --features compute
use knotrail::{compute::*, ordered2::*, snapshot::pin, snapshot::Pin};
use std::error::Error;

/// Your rules. Knotrail decides when to use them.
struct Bill;
impl Operations for Bill {
    type Value = i64;
    type Error = &'static str;

    /// Change this when the rules change.
    fn version(&self) -> Pin {
        pin(b"bill 1")
    }
    /// Two values are the same if this is the same.
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, &'static str> {
        let step = call.node.record;
        println!("  working out {}", step.label);
        let read: Vec<i64> = call
            .inputs
            .iter()
            .filter_map(|i| i.value().copied())
            .collect();
        match (step.label, &read[..]) {
            ("Goods", [price, quantity]) => Ok(price * quantity),
            ("Total", [goods, delivery]) => Ok(goods + delivery),
            _ => match step.get("is") {
                Some(Value::Int(number)) => Ok(number),
                _ => Err("a number is missing"),
            },
        }
    }
}

fn number(id: u64, name: &str, is: i64) -> Result<Edit, Box<dyn Error>> {
    Ok(Edit::PutNode(
        id,
        Body::new(name, 1, &[("is", Value::Int(is))])?,
    ))
}
fn step(id: u64, name: &str, reads: [u64; 2]) -> Result<[Edit; 2], Box<dyn Error>> {
    let mut row = vec![];
    for (slot, target) in (0..).zip(reads) {
        let body = Body::new("READS", 1, &[])?;
        row.push(EdgeDecl {
            id: id * 10 + slot,
            target,
            port: 0,
            weight: 1.0,
            body,
        });
    }
    Ok([
        Edit::PutNode(id, Body::new(name, 1, &[])?),
        Edit::SetRow(id, row),
    ])
}

fn main() -> Result<(), Box<dyn Error>> {
    const TOTAL: u64 = 5;
    // Three numbers, and two steps that read them.
    let mut edits = vec![
        number(1, "Price", 10)?,
        number(2, "Quantity", 3)?,
        number(3, "Delivery", 4)?,
    ];
    edits.extend(step(4, "Goods", [1, 2])?);
    edits.extend(step(TOTAL, "Total", [4, 3])?);

    let mut store = Store::new();
    let first = commit(&store, &[], &edits)?.admit(&mut store)?;
    let options = Options {
        operations: 1000,
        workers: 1,
        remembered: 1 << 20,
        ..Options::DEFAULT
    };

    println!("First run");
    let mut bill = Session::new(Bill, &Graph::open(&store, first)?, options)?;
    bill.observe(&Graph::open(&store, first)?, [])?;
    println!("  total {:?}", bill.value(0, TOTAL));

    println!("Delivery now costs 5");
    let dearer = [number(3, "Delivery", 5)?];
    let second = commit(&store, &[first], &dearer)?.admit(&mut store)?;
    bill.revise(&Graph::open(&store, second)?)?;
    println!("  total {:?}", bill.value(0, TOTAL));

    println!("Back to the first version");
    bill.revise(&Graph::open(&store, first)?)?;
    println!("  total {:?}", bill.value(0, TOTAL));
    Ok(())
}
