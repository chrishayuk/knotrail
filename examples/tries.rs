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
    compute::{Call, Dependence, Evolution, Evolve, Operations, Options, Probe, Session, Trace},
    ordered2::{
        commit, load, Body, Declared, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value,
    },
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
const LEARN: &str = "Learn";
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
/// The use through which a sum reads itself a tick back.
const GOES_ON: Id = 1 << 40;
/// How many inputs the one operation of a wide graph reads.
const WIDTHS: [(&str, u64); 3] = [("wide_40", 40), ("wide_360", 360), ("wide_3600", 3_600)];

/// How often each operation computes its value. What a second time adds is the
/// cost of the consumer.
struct Rules(u32);
impl Operations for Rules {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    /// Only one use reads the past: what goes on from tick to tick.
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.id == GOES_ON)
    }
    /// On the board only values count. The chain keeps all history.
    fn dependence(&self, _: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match target.record.label {
            SUM => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        for _ in 1..self.0 {
            std::hint::black_box(value(std::hint::black_box(&call))?);
        }
        value(&call)
    }
}
fn value(call: &Call<'_, f64>) -> Result<f64, ()> {
    {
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
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARN
    }
    /// Declares one cell anew, and says how many ticks there were.
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let tick = *value as u64;
        let count = Body::new(CELL, 1, &[("count", Value::Uint(tick + 1))]);
        let cell = scatter(tick, node.id - 1_000_001);
        count.map_or(vec![], |body| vec![Edit::PutNode(cell, body)])
    }
}
/// A graph that learns: each tick runs on what the one before it declared.
fn evolve(name: &str, times: u32, cells: u64, graph: Vec<Declared>, steps: u64) -> Outcome<()> {
    let learner = (1_000_001 + cells, Body::new(LEARN, 1, &[])?, vec![]);
    let mut store = Store::new();
    let all = graph.into_iter().chain([learner]).map(Ok::<_, GraphError>);
    let tip = load(&store, SOURCE, all)?.admit(&mut store)?;
    let first = Graph::open(&store, tip)?;
    let mut evolution = Evolution::new(Rules(times), &first, Options::DEFAULT)?;
    let time = |what: &str, count: u64, run: &mut dyn FnMut(u64) -> Outcome<()>| {
        let (start, begun) = (instructions::retired(), Instant::now());
        (0..count).try_for_each(&mut *run)?;
        let us = begun.elapsed().as_secs_f64() * 1e6 / count as f64;
        let took = instructions::retired()
            .zip(start)
            .map_or(0, |(end, start)| end - start);
        println!(
            "{name}_{what} thousand_instructions={:.1} live_kb={:.0} us={us:.1}",
            took as f64 / count as f64 / 1e3,
            counting::live() as f64 / 1e3
        );
        Outcome::Ok(())
    };
    let observed = |tick: u64| {
        let given = (1..=cells).map(|cell| (cell, 1.0));
        given
            .chain([(1_000_001 + cells, tick as f64)])
            .collect::<Vec<_>>()
    };
    let warm = 3;
    for tick in 0..warm {
        evolution.observe(&mut store, observed(tick))?;
    }
    time("tick", steps, &mut |n| {
        evolution.observe(&mut store, observed(warm + n))?;
        Ok(())
    })?;
    let last = warm + steps - 1;
    // A correction at the last tick, and one that ten ticks follow.
    for (what, tick) in [("fix_last", last), ("fix_past", last - 10)] {
        time(what, steps, &mut |n| {
            let value = Some(n as f64 + 2.0);
            evolution.intervene(&mut store, tick, scatter(n, cells), value)?;
            Ok(())
        })?;
    }
    Ok(())
}
/// The same for long, with a correction now and then. Says what each part cost, to
/// show whether it grows.
fn evolve_long(
    times: u32,
    cells: u64,
    graph: Vec<Declared>,
    ticks: u64,
    mode: &str,
) -> Outcome<()> {
    const PARTS: u64 = 8;
    /// Ticks from one correction to the next, and how far each reaches back.
    const EACH: u64 = 10;
    let learner = 1_000_001 + cells;
    let node = (learner, Body::new(LEARN, 1, &[])?, vec![]);
    let mut store = Store::new();
    let all = graph.into_iter().chain([node]).map(Ok::<_, GraphError>);
    let tip = load(&store, SOURCE, all)?.admit(&mut store)?;
    let first = Graph::open(&store, tip)?;
    let options = Options {
        held_ticks: if mode.contains("held") { 50 } else { u64::MAX },
        ..Options::DEFAULT
    };
    let mut evolution = Evolution::new(Rules(times), &first, options)?;
    let mut tick = 0;
    for part in 0..PARTS {
        let (mut observing, mut correcting, mut corrections) = (0, 0, 0);
        for _ in 0..ticks / PARTS {
            let given = (1..=cells).map(|cell| (cell, (scatter(tick + cell, 5)) as f64));
            let seen = if mode.contains("few") { 10 } else { cells };
            let given: Vec<_> = given
                .take(seen as usize)
                .chain([(learner, tick as f64)])
                .collect();
            let start = instructions::retired().unwrap_or(0);
            evolution.observe(&mut store, given)?;
            let end = instructions::retired().unwrap_or(0);
            observing += end - start;
            if tick % EACH == EACH - 1 {
                let value = Some(tick as f64 + 0.5);
                let at = tick + 1 - EACH;
                evolution.intervene(&mut store, at, scatter(tick, cells), value)?;
                correcting += instructions::retired().unwrap_or(0) - end;
                corrections += 1;
            }
            tick += 1;
            if mode.contains("release") && tick % 100 == 0 {
                evolution.release(&store, tick - 50)?;
            }
        }
        println!(
            "evolve_long part={part} ticks={tick} tick_thousand={:.0} correction_thousand={:.0} live_kb={:.0}",
            observing as f64 / (ticks / PARTS) as f64 / 1e3,
            correcting as f64 / corrections.max(1) as f64 / 1e3,
            counting::live() as f64 / 1e3
        );
    }
    if mode.contains("profile") {
        println!("ready");
        for n in 0..12 {
            evolution.release(&store, tick)?;
            evolution.intervene(&mut store, tick - 1_000, 5, Some(n as f64 + 0.125))?;
        }
        return Ok(());
    }
    let before = counting::live();
    if !mode.contains("release") {
        evolution.release(&store, tick - 50)?;
    }
    println!(
        "released at the end live_kb={:.0} -> {:.0}",
        before as f64 / 1e3,
        counting::live() as f64 / 1e3
    );
    for back in [20, 40, 100, 400, 1_600] {
        if back < tick {
            let start = instructions::retired().unwrap_or(0);
            let value = Some(back as f64 + 0.25);
            let done = evolution
                .intervene(&mut store, tick - back, 5, value)
                .map(|e| e.trace.events().count());
            println!(
                "correction back={back} million={:.1} live_kb={:.0} {done:?}",
                (instructions::retired().unwrap_or(0) - start) as f64 / 1e6,
                counting::live() as f64 / 1e3
            );
        }
    }
    // One whose result was read by nobody since: only the results behind it.
    let start = instructions::retired().unwrap_or(0);
    evolution.demand(&store, tick - 1_000, [cells + 91])?;
    println!(
        "one result of the past million={:.1} live_kb={:.0}",
        (instructions::retired().unwrap_or(0) - start) as f64 / 1e6,
        counting::live() as f64 / 1e3
    );
    let all = counting::live();
    drop(evolution);
    println!(
        "without the evolution live_kb={:.0} -> {:.0}",
        all as f64 / 1e3,
        counting::live() as f64 / 1e3
    );
    Ok(())
}
/// What a correction costs by how much rests on it, 1,600 ticks back.
fn evolve_reach(graph: Vec<Declared>, cells: u64, ticks: u64, mode: &str) -> Outcome<()> {
    const BACK: u64 = 1_600;
    let learner = 1_000_001 + cells;
    let (total, goes_on, shows) = (cells + 91, learner + 1, learner + 2);
    let sum = |uses| Ok::<_, GraphError>((Body::new(SUM, 1, &[])?, uses));
    let mut graph = graph;
    graph.push((learner, Body::new(LEARN, 1, &[])?, vec![]));
    let (body, uses) = sum(vec![reads(GOES_ON, goes_on, &[])?])?;
    graph.push((goes_on, body, uses));
    let both = vec![
        reads(GOES_ON + 1, goes_on, &[])?,
        reads(GOES_ON + 2, total, &[])?,
    ];
    let (body, uses) = sum(both)?;
    graph.push((shows, body, uses));
    let mut store = Store::new();
    let all = graph.into_iter().map(Ok::<_, GraphError>);
    let tip = load(&store, SOURCE, all)?.admit(&mut store)?;
    let first = Graph::open(&store, tip)?;
    let options = Options {
        held_ticks: if mode.contains("held") { 50 } else { u64::MAX },
        ..Options::DEFAULT
    };
    let mut evolution = Evolution::new(Rules(1), &first, options)?;
    for tick in 0..ticks {
        let given = (1..=cells).map(|cell| (cell, (scatter(tick + cell, 5)) as f64));
        evolution.observe(&mut store, given.chain([(learner, tick as f64)]))?;
        if mode.contains("release") && tick % 100 == 99 {
            evolution.release(&store, tick - 49)?;
        }
    }
    // A cell of one tick, what every later tick goes on from, and what a learner
    // concluded, which every later graph has until the same cell is declared again.
    let node = match mode {
        m if m.contains("little") => 5,
        m if m.contains("results") => goes_on,
        _ => learner,
    };
    let (at, before) = (ticks - BACK, counting::live());
    let (start, begun) = (instructions::retired().unwrap_or(0), Instant::now());
    let done = evolution.intervene(&mut store, at, node, Some(at as f64 + 0.25 + 1e6))?;
    println!(
        "{mode} million={:.1} ms={:.0} examined={} commits={} live_mb={:.0} -> {:.0}",
        (instructions::retired().unwrap_or(0) - start) as f64 / 1e6,
        begun.elapsed().as_secs_f64() * 1e3,
        done.trace.events().count(),
        done.commits.len(),
        before as f64 / 1e6,
        counting::live() as f64 / 1e6
    );
    Ok(())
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
/// Changes that stay, one after another, and what the session took to build.
fn keep(
    name: &str,
    session: &mut Session<Rules>,
    graph: &Graph<'_>,
    cells: u64,
    steps: u64,
    built: u64,
) -> Outcome<()> {
    let start = instructions::retired();
    let calls = counting::calls();
    for n in 0..steps {
        session.intervene(graph, 0, scatter(n, cells), Some(n as f64 + 2.0))?;
    }
    let took = instructions::retired()
        .zip(start)
        .map_or(0, |(end, start)| end - start);
    println!(
        "{name}_kept thousand_instructions={:.1} allocations={:.0} first_million_instructions={:.2} live_kb={:.0}",
        took as f64 / steps as f64 / 1e3,
        (counting::calls() - calls) as f64 / steps as f64,
        built as f64 / 1e6,
        counting::live() as f64 / 1e3,
    );
    Ok(())
}
fn session_of(times: u32, g: &Graph<'_>, cells: u64, is_wide: bool) -> Outcome<Session<Rules>> {
    let mut session = Session::new(Rules(times), g, Options::DEFAULT)?;
    if is_wide {
        assert!(session.skip_provenance(g)?);
    }
    session.observe(g, (1..=cells).map(|cell| (cell, 1.0)))?;
    Ok(session)
}
/// Each step declares one cell anew, and the session goes on with that commit.
fn learn(
    name: &str,
    mut session: Session<Rules>,
    mut store: Store<'_>,
    mut tip: Pin,
    cells: u64,
    steps: u64,
) -> Outcome<()> {
    let mut took = 0;
    for n in 0..steps {
        let count = Body::new(CELL, 1, &[("count", Value::Uint(n + 1))])?;
        let edits = [Edit::PutNode(scatter(n, cells), count)];
        tip = commit(&store, &[tip], &edits)?.admit(&mut store)?;
        let graph = Graph::open(&store, tip)?;
        let start = instructions::retired();
        session.revise(&graph)?;
        took += instructions::retired()
            .zip(start)
            .map_or(0, |(end, start)| end - start);
    }
    println!(
        "{name}_learned thousand_instructions={:.1}",
        took as f64 / steps as f64 / 1e3
    );
    Ok(())
}
/// Like a learned model with counts: links under groups of 8, and a reader over
/// all groups.
fn groups(width: u64) -> impl Iterator<Item = Result<Declared, GraphError>> {
    const EACH: u64 = 8;
    let cells = width * EACH;
    (1..=cells + width + 1).map(move |id| {
        if id <= cells {
            return Ok((id, Body::new(CELL, 1, &[])?, vec![]));
        }
        let from: Vec<Id> = match id <= cells + width {
            true => (1..=EACH).map(|n| (id - cells - 1) * EACH + n).collect(),
            false => (cells + 1..=cells + width).collect(),
        };
        let uses = (1..)
            .zip(from)
            .map(|(slot, from)| reads(id * 10_000 + slot, from, &[]));
        Ok((id, Body::new(SUM, 1, &[])?, uses.collect::<Result<_, _>>()?))
    })
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1);
    let tries = args.next().map_or(Ok(TRIES), |n| n.parse())?;
    let only = args.next().filter(|name| name != "all");
    let times = args.next().map_or(Ok(1), |n| n.parse())?;
    let is_wanted = |name: &str| only.as_ref().is_none_or(|only| only == name);
    if is_wanted("board") {
        let mut store = Store::new();
        let tip = load(&store, SOURCE, board())?.admit(&mut store)?;
        let g = Graph::open(&store, tip)?;
        let (last, uses) = g.counts()?;
        println!("board operations={last} uses={uses}");
        let mut session = Session::new(Rules(times), &g, Options::DEFAULT)?;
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
        let mut session = Session::new(Rules(times), &g, Options::DEFAULT)?;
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
    let shapes = WIDTHS.into_iter().chain([("groups_360", 360)]);
    for (name, width) in shapes.filter(|(name, _)| is_wanted(name)) {
        let mut store = Store::new();
        let is_wide = name.starts_with("wide");
        let (tip, cells) = match is_wide {
            true => (load(&store, SOURCE, wide(width))?.admit(&mut store)?, width),
            false => (
                load(&store, SOURCE, groups(width))?.admit(&mut store)?,
                width * 8,
            ),
        };
        let g = Graph::open(&store, tip)?;
        let last = g.counts()?.0;
        let start = instructions::retired();
        let mut session = session_of(times, &g, cells, is_wide)?;
        let built = instructions::retired()
            .zip(start)
            .map_or(0, |(end, start)| end - start);
        // Before any trial has kept what it read.
        keep(
            &format!("{name}_untried"),
            &mut session,
            &g,
            cells,
            tries.min(300),
            built,
        )?;
        {
            let mut store = Store::new();
            let tip = match is_wide {
                true => load(&store, SOURCE, wide(width))?.admit(&mut store)?,
                false => load(&store, SOURCE, groups(width))?.admit(&mut store)?,
            };
            let session = session_of(times, &Graph::open(&store, tip)?, cells, is_wide)?;
            learn(name, session, store, tip, cells, tries.min(300))?;
        }
        measure(name, &mut session, last, tries, &|probe, n| {
            Ok(probe.intervene(&g, 0, scatter(n, cells), Some(n as f64 + 2.0))?)
        })?;
        keep(name, &mut session, &g, cells, tries.min(300), built)?;
    }
    if let Some(mode) = only.as_ref().filter(|name| name.starts_with("reach_")) {
        let graph = groups(90).collect::<Result<_, _>>()?;
        return evolve_reach(graph, 90 * 8, tries, mode);
    }
    if only
        .as_deref()
        .is_some_and(|name| name.starts_with("evolve_long"))
    {
        let mode = only.clone().unwrap_or_default();
        let graph = groups(90).collect::<Result<_, _>>()?;
        return evolve_long(times, 90 * 8, graph, tries, &mode);
    }
    let steps = tries.min(30);
    if is_wanted("evolve_wide_360") {
        let graph = wide(360).collect::<Result<_, _>>()?;
        evolve("evolve_wide_360", times, 360, graph, steps)?;
    }
    if is_wanted("evolve_wide_3600") {
        let graph = wide(3_600).collect::<Result<_, _>>()?;
        evolve("evolve_wide_3600", times, 3_600, graph, steps)?;
    }
    if is_wanted("evolve_groups_360") {
        let graph = groups(360).collect::<Result<_, _>>()?;
        evolve("evolve_groups_360", times, 360 * 8, graph, steps)?;
    }
    Ok(())
}
fn main() {
    finish(run());
}
