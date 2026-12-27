//! A ceiling on the memory of a call. The caller counts what its program has
//! allocated and lets the engine ask whether to go on.
//!
//! cargo run --release --example ceiling --features compute -- 100000 4
//!
//! The numbers are the operations and the threads. Stops the first tick, which
//! runs everything, at several ceilings, and reports how far each was passed.
#[path = "support/counting.rs"]
mod counting;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Budget, Call, Operations, Options, Refusal, Session},
    ordered2::{load, Body, Declared, EdgeDecl, Graph, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::{env, sync::Arc};
use support::{finish, Outcome};

/// Operations in a chain. Each reads the one before it.
const CHAIN: u64 = 10;
/// Names where the graph came from.
const SOURCE: Pin = [1; 32];
const LABEL: &str = "Shift";
const ROLE: &str = "READS";
/// Numbers in one result.
const WIDTH: usize = 64;
const RESULT: usize = WIDTH * size_of::<f64>();
/// Ceilings to try, in hundredths of what the call needs without one.
const CEILINGS: [usize; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 20, 30, 45, 60, 75, 90, 99];
/// More than this for each operation is a mistake.
const MOST: usize = 32;

struct Shift;
impl Operations for Shift {
    type Value = Vec<f64>;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &Vec<f64>) -> Pin {
        let bytes: Vec<u8> = value.iter().flat_map(|x| x.to_le_bytes()).collect();
        pin(&bytes)
    }
    fn size(&self, value: &Vec<f64>) -> usize {
        size_of_val(value.as_slice())
    }
    fn run(&self, call: Call<'_, Vec<f64>>) -> Result<Vec<f64>, ()> {
        let mut inputs = call.inputs.iter().filter_map(|input| input.value());
        let before = inputs.next().cloned();
        let own = call.node.id as f64;
        let mut value = before.unwrap_or_else(|| vec![own; WIDTH]);
        value.rotate_left(1);
        value[0] += own;
        Ok(value)
    }
}
fn row(id: Id) -> Result<Declared, GraphError> {
    let before = (id % CHAIN != 1).then(|| id - 1);
    let uses = before.map(|target| {
        Ok(EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(ROLE, 1, &[])?,
        })
    });
    let uses = uses.into_iter().collect::<Result<Vec<_>, GraphError>>()?;
    Ok((id, Body::new(LABEL, 1, &[])?, uses))
}
/// Ends a call once the program holds more bytes than this.
fn up_to(ceiling: usize) -> Budget {
    Budget {
        stop: Some(Arc::new(move || counting::live() > ceiling)),
        ..Budget::UNLIMITED
    }
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1).map(|n| n.parse::<usize>());
    let operations = args
        .next()
        .unwrap_or(Ok(10_000))?
        .next_multiple_of(CHAIN as usize);
    let workers = args.next().unwrap_or(Ok(1))?;
    let options = Options {
        operations: usize::MAX,
        workers,
        remembered: 0,
        ..Options::DEFAULT
    };
    let mut store = Store::new();
    let rows = (1..=operations as Id).map(row);
    let tip = load(&store, SOURCE, rows)?.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;

    let start = counting::live();
    counting::take_peak();
    let mut free = Session::new(Shift, &graph, options.clone())?;
    let creating = counting::take_peak() - start;
    println!("creating_kb={}", creating / 1024);
    let start = counting::live();
    counting::take_peak();
    free.observe(&graph, [])?;
    let needed = counting::take_peak() - start;
    drop(free);
    println!(
        "operations={operations} workers={workers} needed_kb={}",
        needed / 1024
    );

    let mut session = Session::new(Shift, &graph, options)?;
    let start = counting::live();
    let mut worst = 0;
    for part in CEILINGS {
        let ceiling = start + needed * part / 100;
        session.change_options(|o| o.budget = up_to(ceiling));
        counting::take_peak();
        let refused = session.observe(&graph, []);
        let peak = counting::take_peak();
        assert!(matches!(refused, Err(Refusal::Stopped)), "part {part}");
        drop(refused);
        let over = peak.saturating_sub(ceiling);
        worst = worst.max(over);
        assert_eq!(session.ticks(), 0);
        let left = counting::live() as isize - start as isize;
        println!(
            "ceiling_kb={} passed_by_kb={} left_behind_kb={}",
            (ceiling - start) / 1024,
            over / 1024,
            left / 1024
        );
    }
    println!("worst_kb={} result_bytes={RESULT}", worst / 1024);
    assert!(worst <= MOST * operations + 2 * workers * RESULT);
    session.change_options(|o| o.budget = Budget::UNLIMITED);
    session.observe(&graph, [])?;
    let last = session.value(0, operations as Id);
    println!("without a ceiling it completes: {}", last.is_some());
    Ok(())
}
fn main() {
    finish(run());
}
