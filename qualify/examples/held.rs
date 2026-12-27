//! Does a step cost what it affects, or what the session holds?
//!
//! cargo run --release -p knotrail-qualify --example held -- 1000 10
//!
//! A third number says how many of the occurrences read their own value of
//! one tick ago. By default all of them do.
//!
//! The two numbers are how many occurrences there are and how many ticks are
//! held, so the session holds their product in results. Every step below
//! touches one occurrence. Run it at several sizes and compare the lines: a
//! figure that grows with the product, and not with what the last column
//! says was examined, is a cost of holding.
//!
//! Times are medians on whatever machine this runs on. The counts are exact.
use knotrail::{
    compute::{Call, Dependence, Operations, Options, Refusal, Session, Spent},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use knotrail_qualify::{Meter, Outcome};
use std::{env, time::Instant};

#[global_allocator]
static METER: Meter = Meter;

const TOTAL: &str = "Total";
const YESTERDAY: &str = "YESTERDAY";
/// The occurrence that every step touches.
const SUBJECT: Id = 1;
const ROUNDS: usize = 21;
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};

/// Each occurrence adds what arrives to its own total of yesterday.
struct Totals;
impl Operations for Totals {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let before = call.inputs.iter().filter_map(|i| i.value()).sum::<u64>();
        Ok(before + call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
fn yesterday(edge: Id, of: Id) -> Outcome<EdgeDecl> {
    Ok(EdgeDecl {
        id: edge,
        target: of,
        port: 0,
        weight: 1.0,
        body: Body::new(YESTERDAY, 1, &[])?,
    })
}
/// One kind of step, measured over some rounds.
struct Line {
    name: &'static str,
    millis: Vec<f64>,
    spent: Spent,
}
impl Line {
    fn print(mut self) {
        self.millis.sort_by(f64::total_cmp);
        let (logical, physical) = (self.spent.logical, self.spent.physical);
        println!(
            "{:<22} ms={:<10.4} examined={:<9} uses={:<9} ran={:<9} doubted={}",
            self.name,
            self.millis[self.millis.len() / 2],
            logical.operations,
            logical.reads,
            physical.operations,
            self.spent.invalidated,
        );
    }
}
type Step<'a> = dyn FnMut(&mut Session<Totals>, usize) -> Result<(), Refusal<String>> + 'a;
fn measure(name: &'static str, session: &mut Session<Totals>, step: &mut Step<'_>) -> Outcome<()> {
    measure_for(ROUNDS, name, session, step)
}
fn measure_for(
    rounds: usize,
    name: &'static str,
    session: &mut Session<Totals>,
    step: &mut Step<'_>,
) -> Outcome<()> {
    let (mut millis, mut spent) = (vec![], Spent::default());
    for round in 0..rounds {
        let start = Instant::now();
        step(session, round).map_err(|e| format!("{name}: {e:?}"))?;
        millis.push(start.elapsed().as_secs_f64() * 1e3);
        // That of the last call of the step. It is the same in every round.
        spent = session.spent();
    }
    Line {
        name,
        millis,
        spent,
    }
    .print();
    Ok(())
}
fn steps(session: &mut Session<Totals>, graph: &Graph<'_>) -> Outcome<()> {
    let last = |s: &Session<Totals>| s.ticks() - 1;
    measure("read a value", session, &mut |s, _| {
        std::hint::black_box((s.value(last(s), SUBJECT), s.cause(last(s), SUBJECT)));
        Ok(())
    })?;
    measure("settle, nothing to do", session, &mut |s, _| {
        s.settle(graph).map(drop)
    })?;
    measure("demand one, held", session, &mut |s, _| {
        s.demand(graph, last(s), [SUBJECT]).map(drop)
    })?;
    measure("intervene, last tick", session, &mut |s, round| {
        s.intervene(graph, last(s), SUBJECT, Some(round as u64 + 7))
            .map(drop)
    })?;
    measure("restore, last tick", session, &mut |s, round| {
        // Every second round has something to restore.
        let value = (round % 2 == 0).then_some(1);
        s.intervene(graph, last(s), SUBJECT, value).map(drop)
    })?;
    session.intervene(graph, last(session), SUBJECT, None)?;
    measure(
        "withdraw or reinstate",
        session,
        &mut |s, round| match round % 2 {
            0 => s.withdraw(graph, last(s), SUBJECT).map(drop),
            _ => s.reinstate(graph, last(s), SUBJECT).map(drop),
        },
    )?;
    // It runs everything behind the tick, which is all that is held here.
    measure_for(3, "check the last tick", session, &mut |s, _| {
        s.check(graph, [last(s)]).map(drop)
    })?;
    measure("observe one more tick", session, &mut |s, round| {
        s.observe(graph, [(SUBJECT, round as u64)]).map(drop)
    })?;
    Ok(())
}
fn run(width: u64, ticks: u64, remembering: u64) -> Outcome<()> {
    let mut edits = vec![];
    for id in 1..=width {
        edits.push(Edit::PutNode(id, Body::new(TOTAL, 1, &[])?));
        // The first ones read their own total of yesterday. The others only
        // have what is observed at them.
        if id <= remembering {
            edits.push(Edit::SetRow(id, vec![yesterday(id, id)?]));
        }
    }
    let mut store = Store::new();
    let first = commit(&store, &[], &edits)?.admit(&mut store)?;
    // Revisions that give the subject a use under a new identity. Nothing it
    // computes changes.
    let mut tips = vec![first];
    for round in 0..ROUNDS as u64 {
        let row = vec![yesterday(width + 1 + round, SUBJECT)?];
        let parent = [tips[tips.len() - 1]];
        tips.push(commit(&store, &parent, &[Edit::SetRow(SUBJECT, row)])?.admit(&mut store)?);
    }
    let graph = Graph::open(&store, first)?;
    let before = Meter::live();
    let start = Instant::now();
    let mut session = Session::new(Totals, &graph, LIMITS)?;
    for _ in 0..ticks {
        // The last tick observes the subject, so that it can be withdrawn.
        session.observe(&graph, [(SUBJECT, 1)])?;
    }
    println!(
        "held={} occurrences={width} ticks={ticks} built_s={:.1} bytes_each={}",
        width * ticks,
        start.elapsed().as_secs_f64(),
        (Meter::live() - before) as u64 / (width * ticks),
    );
    println!("-- every result has its provenance");
    steps(&mut session, &graph)?;
    println!("-- stopping where values stay the same");
    let start = Instant::now();
    let is_skipping = session.skip_provenance(&graph)?;
    println!(
        "begin: {is_skipping} in {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    steps(&mut session, &graph)?;
    println!("-- another revision, which affects the subject at every tick");
    measure("revise", &mut session, &mut |s, round| {
        let graph = Graph::open(&store, tips[round + 1]).map_err(Refusal::Graph)?;
        s.revise(&graph).map(drop)
    })?;
    Ok(())
}
fn main() {
    let mut sizes = env::args().skip(1).map(|n| n.parse::<u64>());
    let mut size = |default| sizes.next().unwrap_or(Ok(default));
    let outcome = (|| {
        let (width, ticks) = (size(1_000)?, size(10)?);
        run(width, ticks, size(width)?)
    })();
    if let Err(reason) = outcome {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}
