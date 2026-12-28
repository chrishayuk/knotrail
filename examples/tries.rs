//! What it costs to try one change after another on a small graph and take each
//! back, as a search does. Counts instructions and allocations, which a busy
//! machine changes far less than times.
//!
//! cargo run --release --example tries --features compute
//!
//! A number changes how many are tried of each kind, and a name after it runs
//! only the graph of that name.
#[path = "support/counting.rs"]
mod counting;
#[path = "support/instructions.rs"]
mod instructions;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Probe, Session, Trace},
    ordered2::{load, Body, Declared, EdgeDecl, Graph, Occurrence, Outgoing, Store, Value},
    pin, Error as GraphError, Id, Pin,
};
use std::{env, time::Instant};
use support::{finish, scatter, Outcome};

/// Names where the graphs came from.
const SOURCE: Pin = [1; 32];
/// Holds one of a few states.
const CELL: &str = "Cell";
/// One if every cell it reads is in the state that the use names.
const MATCH: &str = "Match";
/// Adds what it reads, with its own weight.
const TERM: &str = "Term";
/// Adds what it reads and what was observed for it.
const SUM: &str = "Sum";
const READS: &str = "READS";
const MASK: &str = "mask";
const WEIGHT: &str = "weight";

const CELLS: u64 = 42;
const TERMS: u64 = 60;
/// Matches of each term.
const MATCHES: u64 = 27;
/// A match reads two cells at least, and fewer than this many more.
const MORE: u64 = 5;
const STATES: u64 = 3;
/// Operations of the chain. Each reads the ones before it, three at most.
const LINKS: u64 = 200;
const BACK: u64 = 3;
const TRIES: u64 = 2_000;
/// How many inputs the one operation of a wide graph reads.
const WIDTHS: [(&str, u64); 3] = [("wide_40", 40), ("wide_360", 360), ("wide_3600", 3_600)];

struct Rules;
impl Operations for Rules {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    /// On the board only values count. The chain keeps all history.
    fn dependence(&self, _: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match target.record.label {
            SUM => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let inputs = call.inputs.iter();
        let sum = || {
            inputs
                .clone()
                .filter_map(|input| input.value())
                .sum::<f64>()
        };
        Ok(match call.node.record.label {
            MATCH => {
                // The first cell that fails decides, and the rest is not read.
                let fits = |input: &knotrail::compute::Input<'_, f64>| {
                    let state = input.value().map_or(0, |value| *value as u64);
                    input.edge.record.get(MASK) == Some(Value::Uint(state))
                };
                f64::from(call.inputs.iter().all(fits))
            }
            TERM => match call.node.record.get(WEIGHT) {
                Some(Value::Float(weight)) => weight * sum(),
                _ => return Err(()),
            },
            _ => call.observed.copied().unwrap_or(0.0) + sum(),
        })
    }
}
fn reads(id: Id, target: Id, properties: &[(&str, Value<'_>)]) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(READS, 1, properties)?,
    })
}
/// Cells, then matches, then terms, and last what adds all terms.
fn board() -> impl Iterator<Item = Result<Declared, GraphError>> {
    let (matches, terms) = (CELLS + TERMS * MATCHES, CELLS + TERMS * (MATCHES + 1));
    let edge = |id: Id, slot: u64| id * 1_000 + slot;
    (1..=terms + 1).map(move |id| {
        let (body, uses): (_, Vec<_>) = if id <= CELLS {
            (
                Body::new(CELL, 1, &[("group", Value::Uint(id % 7))]),
                vec![],
            )
        } else if id <= matches {
            let count = 2 + scatter(id, MORE) - 1;
            let first = scatter(id, CELLS);
            let uses = (0..count).map(|slot| {
                let mask = Value::Uint(scatter(edge(id, slot), STATES) - 1);
                let target = (first + slot * 8) % CELLS + 1;
                reads(edge(id, slot), target, &[(MASK, mask)])
            });
            (Body::new(MATCH, 1, &[]), uses.collect())
        } else if id <= terms {
            let term = id - matches - 1;
            let uses = (0..MATCHES)
                .map(|slot| reads(edge(id, slot), CELLS + term * MATCHES + slot + 1, &[]));
            let weight = Value::Float(0.25 + term as f64);
            let about = Value::Text("a term with a name to read");
            let properties = [
                (WEIGHT, weight),
                ("about", about),
                ("born", Value::Uint(term)),
            ];
            (Body::new(TERM, 1, &properties), uses.collect())
        } else {
            let uses = (0..TERMS).map(|slot| reads(edge(id, slot), matches + slot + 1, &[]));
            (Body::new(SUM, 1, &[]), uses.collect())
        };
        Ok((id, body?, uses.into_iter().collect::<Result<_, _>>()?))
    })
}
fn chain() -> impl Iterator<Item = Result<Declared, GraphError>> {
    (1..=LINKS).map(|id| {
        let uses = (1..=(id - 1).min(BACK)).map(|back| reads(id * 10 + back, id - back, &[]));
        Ok((id, Body::new(SUM, 1, &[])?, uses.collect::<Result<_, _>>()?))
    })
}
/// Many cells, and one sum that reads all of them.
fn wide(width: u64) -> impl Iterator<Item = Result<Declared, GraphError>> {
    (1..=width + 1).map(move |id| {
        if id <= width {
            return Ok((id, Body::new(CELL, 1, &[])?, vec![]));
        }
        let uses = (1..=width).map(|cell| reads(id * 10_000 + cell, cell, &[]));
        Ok((id, Body::new(SUM, 1, &[])?, uses.collect::<Result<_, _>>()?))
    })
}
/// Something to try.
type Try<'t> = &'t dyn Fn(&mut Probe<'_, Rules>, u64) -> Outcome<Trace>;

/// Try many changes, and check that each does what it does for good and leaves
/// nothing behind.
fn measure(
    name: &str,
    session: &mut Session<Rules>,
    last: Id,
    tries: u64,
    try_it: Try,
) -> Outcome<()> {
    let tick = session.ticks() - 1;
    let before = session.cause(tick, last);
    let (mut examined, mut ran, mut undone, mut reads) = (0, 0, 0, 0);
    // The first ones may prepare something.
    for n in 0..tries.min(100) {
        session.probe(|probe| try_it(probe, n))?;
    }
    let (calls, begun, start) = (counting::calls(), instructions::retired(), Instant::now());
    for n in 0..tries {
        session.probe(|probe| {
            try_it(probe, n)?;
            let spent = probe.spent();
            examined += spent.logical.operations;
            ran += spent.physical.operations;
            reads += spent.physical.reads;
            Outcome::Ok(())
        })?;
        undone += session.spent().undone;
    }
    let took = start.elapsed().as_secs_f64() * 1e6 / tries as f64;
    let each = |all: u64| all as f64 / tries as f64;
    let retired = instructions::retired()
        .zip(begun)
        .map(|(end, begun)| end - begun);
    println!(
        "{name} examined={:.1} ran={:.1} reads={:.1} undone={:.1} thousand_instructions={:.1} allocations={:.0} us={took:.1}",
        each(examined),
        each(ran),
        each(reads),
        each(undone),
        retired.map_or(f64::NAN, each) / 1e3,
        each((counting::calls() - calls) as u64),
    );
    assert_eq!(
        (session.ticks() - 1, session.cause(tick, last)),
        (tick, before)
    );
    Ok(())
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1);
    let tries = args.next().map_or(Ok(TRIES), |n| n.parse())?;
    let only = args.next();
    let is_wanted = |name: &str| only.as_ref().is_none_or(|only| only == name);
    if is_wanted("board") {
        let mut store = Store::new();
        let tip = load(&store, SOURCE, board())?.admit(&mut store)?;
        let g = Graph::open(&store, tip)?;
        let (last, uses) = g.counts()?;
        println!("board operations={last} uses={uses}");
        let mut session = Session::new(Rules, &g, Options::DEFAULT)?;
        assert!(session.skip_provenance(&g)?);
        let state = |n: u64| (scatter(n, STATES) - 1) as f64;
        session.observe(&g, (1..=CELLS).map(|cell| (cell, state(cell))))?;
        let change = |n: u64| (scatter(n, CELLS), state(n / 2 + 1_000));
        measure("board_intervene", &mut session, last, tries, &|probe, n| {
            let (cell, value) = change(n);
            Ok(probe.intervene(&g, 0, cell, Some(value))?)
        })?;
        measure("board_observe", &mut session, last, tries, &|probe, n| {
            let (changed, value) = change(n);
            let cells = (1..=CELLS).map(|cell| match cell == changed {
                true => (cell, value),
                false => (cell, state(cell)),
            });
            Ok(probe.observe(&g, cells)?)
        })?;
    }
    if is_wanted("chain") {
        let mut store = Store::new();
        let tip = load(&store, SOURCE, chain())?.admit(&mut store)?;
        let g = Graph::open(&store, tip)?;
        println!("chain operations={LINKS} uses={}", g.counts()?.1);
        let mut session = Session::new(Rules, &g, Options::DEFAULT)?;
        session.observe(&g, [(1, 1.0)])?;
        // Everything behind the change follows, half of the chain on average.
        measure(
            "chain_intervene",
            &mut session,
            LINKS,
            tries,
            &|probe, n| Ok(probe.intervene(&g, 0, scatter(n, LINKS), Some(-(n as f64)))?),
        )?;
        measure("chain_observe", &mut session, LINKS, tries, &|probe, n| {
            Ok(probe.observe(&g, [(1, 1.0), (scatter(n, LINKS), n as f64)])?)
        })?;
    }
    for (name, width) in WIDTHS.into_iter().filter(|(name, _)| is_wanted(name)) {
        let mut store = Store::new();
        let tip = load(&store, SOURCE, wide(width))?.admit(&mut store)?;
        let g = Graph::open(&store, tip)?;
        let mut session = Session::new(Rules, &g, Options::DEFAULT)?;
        assert!(session.skip_provenance(&g)?);
        session.observe(&g, (1..=width).map(|cell| (cell, 1.0)))?;
        measure(name, &mut session, width + 1, tries, &|probe, n| {
            Ok(probe.intervene(&g, 0, scatter(n, width), Some(n as f64 + 2.0))?)
        })?;
    }
    Ok(())
}
fn main() {
    finish(run());
}
