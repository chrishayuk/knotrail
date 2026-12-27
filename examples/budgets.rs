//! A price list in which every total reads the one before. Each change may only
//! take so much work, and the caller can stop it at any moment.
//!
//! cargo run --example budgets --features compute
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use std::{
    fmt::Debug,
    sync::Arc,
    time::{Duration, Instant},
};

const PRICE: &str = "Price";
const TOTAL: &str = "Total";
const READS: &str = "READS";
const TOTALS: u64 = 100;
const LAST: u64 = TOTALS + 1;
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

struct Sheet;
impl Operations for Sheet {
    type Value = u64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        knotrail::snapshot::pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, &'static str> {
        let read: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        match call.node.record.label {
            PRICE => call.observed.copied().ok_or("no price"),
            _ => Ok(read + 1),
        }
    }
}
fn edits() -> Result<Vec<Edit>, String> {
    let node = |id, label| {
        let body = Body::new(label, 1, &[]).map_err(text)?;
        Ok::<_, String>(Edit::PutNode(id, body))
    };
    let mut edits = vec![node(1, PRICE)?];
    for id in 2..=LAST {
        edits.push(node(id, TOTAL)?);
        let body = Body::new(READS, 1, &[]).map_err(text)?;
        edits.push(Edit::SetRow(
            id,
            vec![EdgeDecl {
                id,
                target: id - 1,
                port: 0,
                weight: 1.0,
                body,
            }],
        ));
    }
    Ok(edits)
}
fn text(e: impl Debug) -> String {
    format!("{e:?}")
}
fn main() -> Result<(), String> {
    let mut store = Store::new();
    let first = commit(&store, &[], &edits()?).map_err(text)?;
    let first = first.admit(&mut store).map_err(text)?;
    let graph = Graph::open(&store, first).map_err(text)?;
    let mut sheet = Session::new(Sheet, &graph, LIMITS).map_err(text)?;
    sheet.observe(&graph, [(1, 5)]).map_err(text)?;
    println!("computed: {:?}", sheet.spent());

    // Half of what this change wakes would fit, so none of it happens.
    let half = Work {
        operations: TOTALS / 2,
        ..Work::UNLIMITED
    };
    sheet.change_options(|o| {
        o.budget = Budget {
            logical: half,
            ..Budget::UNLIMITED
        }
    });
    let refusal = sheet.intervene(&graph, 0, 1, Some(7)).unwrap_err();
    println!(
        "refused: {refusal:?}, the last total is {:?}",
        sheet.value(0, LAST)
    );
    assert_eq!(sheet.value(0, LAST), Some(&(5 + TOTALS)));

    sheet.change_options(|o| o.budget = Budget::UNLIMITED);
    sheet.intervene(&graph, 0, 1, Some(7)).map_err(text)?;
    assert_eq!(sheet.value(0, LAST), Some(&(7 + TOTALS)));

    // The old price again. Everything is remembered, so nothing runs, but the
    // change is still as large as it was.
    sheet.intervene(&graph, 0, 1, None).map_err(text)?;
    let spent = sheet.spent();
    println!(
        "went back: {} operations count, {} ran",
        spent.logical.operations, spent.physical.operations
    );
    assert_eq!(
        (spent.logical.operations, spent.physical.operations),
        (LAST, 0)
    );

    // A deadline that has already passed.
    let deadline = Instant::now();
    sheet.change_options(|o| {
        o.budget = Budget {
            stop: Some(Arc::new(move || deadline.elapsed() >= Duration::ZERO)),
            ..Budget::UNLIMITED
        }
    });
    let refusal = sheet.observe(&graph, [(1, 6)]).unwrap_err();
    println!("too late: {refusal:?} after {} tick", sheet.ticks());
    assert_eq!((refusal, sheet.ticks()), (Refusal::Stopped, 1));
    Ok(())
}
