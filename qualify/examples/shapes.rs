//! What a step costs in graphs of different shapes.
//!
//! cargo run --release -p knotrail-qualify --example shapes -- chain 1000
//!
//! The first word is the shape, the number is its size, and a second number
//! is how many ticks are held before anything is measured:
//!
//! - chain: each operation reads the one before it. The second one keeps
//!   only whether its input is odd, so some changes end there.
//! - fan-in: one operation reads all the others.
//! - fan-out: all the others read one operation.
//! - on-demand: every operation reads only its own result of the tick before,
//!   and nothing was asked for yet.
//! - resumed: the same, saved and taken up again.
//! - burst: the same, with many changes before anything is read.
//!
//! Every step changes or asks for one occurrence. Compare the lines at
//! several sizes: a time that grows where the counts stay the same is a cost
//! of what the session holds, and not of what the step affects.
//!
//! Times are a median and the worst of some rounds, on whatever machine this
//! runs on. The counts are exact.
use knotrail::{
    compute::{
        Call, Codec, Dependence, Evaluation, Operations, Options, Refusal, Session, Sessions, Spent,
    },
    ordered2::{
        commit, Body, Commit, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository,
        Store,
    },
    pin, Id, Pin,
};
use knotrail_qualify::{Meter, Outcome};
use std::{
    env,
    fmt::Debug,
    fs,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
    time::Instant,
};

#[global_allocator]
static METER: Meter = Meter;

const TOTAL: &str = "Total";
const PARITY: &str = "Parity";
const READS: &str = "READS";
const YESTERDAY: &str = "YESTERDAY";
const SAVED: &str = "shapes";
const BRANCH: &str = "main";
const FILE: &str = "knotrail-shapes";
/// The occurrence that every step touches.
const SUBJECT: Id = 1;
const ROUNDS: usize = 21;
/// Above everything that is observed while a shape is built.
const FIRST: u64 = 1_000;
const TICKS: u64 = 4;
/// Bytes of results that the repository may keep.
const ROOM: u64 = 1 << 30;
const BURSTS: [u64; 4] = [1, 10, 100, 1_000];
const OPTIONS: Options = Options::DEFAULT;
/// For a session that computes only what is asked for.
const ASKED: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};

/// A total adds what it reads and what arrives. A parity keeps one bit of it.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let read = call.inputs.iter().filter_map(|i| i.value());
        let sum = read.fold(call.observed.copied().unwrap_or(0), |a, b| {
            a.wrapping_add(*b)
        });
        Ok(if call.node.record.label == PARITY {
            sum % 2
        } else {
            sum
        })
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"u64, little endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// The edits that build a shape, and how many operations it has.
struct Shape {
    edits: Vec<Edit>,
    edges: Id,
}
impl Shape {
    fn new() -> Self {
        Self {
            edits: vec![],
            edges: 0,
        }
    }
    fn node(&mut self, id: Id, label: &str, uses: &[(&str, Id)]) -> Outcome<()> {
        self.edits
            .push(Edit::PutNode(id, Body::new(label, 1, &[])?));
        let mut row = vec![];
        for (label, target) in uses {
            self.edges += 1;
            row.push(EdgeDecl {
                id: self.edges,
                target: *target,
                port: 0,
                weight: 1.0,
                body: Body::new(label, 1, &[])?,
            });
        }
        if !row.is_empty() {
            self.edits.push(Edit::SetRow(id, row));
        }
        Ok(())
    }
    fn chain(size: u64) -> Outcome<Self> {
        let mut shape = Self::new();
        shape.node(SUBJECT, TOTAL, &[])?;
        shape.node(SUBJECT + 1, PARITY, &[(READS, SUBJECT)])?;
        for id in SUBJECT + 2..=size {
            shape.node(id, TOTAL, &[(READS, id - 1)])?;
        }
        Ok(shape)
    }
    fn fan_in(size: u64) -> Outcome<Self> {
        let mut shape = Self::new();
        let all: Vec<_> = (1..=size).map(|id| (READS, id)).collect();
        for id in 1..=size {
            shape.node(id, TOTAL, &[])?;
        }
        shape.node(size + 1, TOTAL, &all)?;
        Ok(shape)
    }
    fn fan_out(size: u64) -> Outcome<Self> {
        let mut shape = Self::new();
        shape.node(SUBJECT, TOTAL, &[])?;
        for id in SUBJECT + 1..=size + 1 {
            shape.node(id, TOTAL, &[(READS, SUBJECT)])?;
        }
        Ok(shape)
    }
    fn apart(size: u64) -> Outcome<Self> {
        let mut shape = Self::new();
        for id in 1..=size {
            shape.node(id, TOTAL, &[(YESTERDAY, id)])?;
        }
        Ok(shape)
    }
}
fn said<T, E: Debug>(name: &str, outcome: Result<T, E>) -> Result<T, String> {
    outcome.map_err(|e| format!("{name}: {e:?}"))
}
type Step<'a> = dyn FnMut(&mut Session<Sums>, usize) -> Result<(), Refusal<String>> + 'a;
/// Run a step some rounds and print what one of them cost.
fn measure(name: &str, session: &mut Session<Sums>, step: &mut Step<'_>) -> Outcome<()> {
    measure_for(ROUNDS, name, session, step)
}
fn measure_for(
    rounds: usize,
    name: &str,
    session: &mut Session<Sums>,
    step: &mut Step<'_>,
) -> Outcome<()> {
    let (mut millis, mut spent, mut peak) = (vec![], Spent::default(), 0);
    for round in 0..rounds {
        let start = Instant::now();
        let (outcome, most) = Meter::peak(|| step(session, round));
        millis.push(start.elapsed().as_secs_f64() * 1e3);
        said(name, outcome)?;
        // Those of the last round.
        (spent, peak) = (session.spent(), most);
    }
    millis.sort_by(f64::total_cmp);
    let (logical, physical) = (spent.logical, spent.physical);
    println!(
        "{name:<26} ms={:<9.4} worst={:<9.4} examined={:<8} uses={:<8} ran={:<8} doubted={:<8} undone={:<4} peak_bytes={peak}",
        millis[millis.len() / 2],
        millis[millis.len() - 1],
        logical.operations,
        logical.reads,
        physical.operations,
        spent.invalidated,
        spent.undone,
    );
    Ok(())
}
/// A value that no step used before, so that no result of an earlier step
/// answers a later one. Odd and even ones take turns.
fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(FIRST);
    NEXT.fetch_add(1, Relaxed)
}
/// An even value that no step used before.
fn fresh_even() -> u64 {
    2 * fresh()
}
fn last(session: &Session<Sums>) -> u64 {
    session.ticks() - 1
}
/// Changes at the subject, which the shape then carries on or not.
fn changes(session: &mut Session<Sums>, graph: &Graph<'_>) -> Outcome<()> {
    measure("change, other parity", session, &mut |s, _| {
        s.intervene(graph, last(s), SUBJECT, Some(fresh()))
            .map(drop)
    })?;
    measure("change, same parity", session, &mut |s, _| {
        s.intervene(graph, last(s), SUBJECT, Some(fresh_even()))
            .map(drop)
    })?;
    measure("change at the first tick", session, &mut |s, _| {
        s.intervene(graph, 0, SUBJECT, Some(fresh_even())).map(drop)
    })?;
    measure("observe one more tick", session, &mut |s, _| {
        s.observe(graph, [(SUBJECT, fresh())]).map(drop)
    })
}
/// Steps on a session that computes only what is asked for.
fn asked(session: &mut Session<Sums>, graph: &Graph<'_>) -> Outcome<()> {
    measure("observe one more tick", session, &mut |s, _| {
        s.observe(graph, [(SUBJECT, fresh())]).map(drop)
    })?;
    measure("observe, then demand one", session, &mut |s, _| {
        s.observe(graph, [(SUBJECT, fresh())])?;
        s.demand(graph, last(s), [SUBJECT]).map(drop)
    })?;
    measure("change, last tick", session, &mut |s, _| {
        s.intervene(graph, last(s), SUBJECT, Some(fresh()))
            .map(drop)
    })?;
    measure_for(1, "settle everything", session, &mut |s, _| {
        s.settle(graph).map(drop)
    })?;
    measure("observe, all settled", session, &mut |s, _| {
        s.observe(graph, [(SUBJECT, fresh())]).map(drop)
    })
}
fn resumed(
    mut session: Session<Sums>,
    first: &Commit,
    store: &Store<'_>,
    graph: &Graph<'_>,
) -> Outcome<()> {
    let directory = env::temp_dir().join(format!("{FILE}-{}", std::process::id()));
    fs::create_dir(&directory)?;
    let outcome = (|| {
        let mut repository = Repository::create(&directory.join(BRANCH), Durability::System)?;
        repository.publish_packed(BRANCH, first, &[])?;
        let sessions = Arc::new(Sessions::of(&mut repository, Bytes, ROOM)?);
        let start = Instant::now();
        sessions.save(&mut repository, SAVED, &mut session)?;
        let written = sessions.written();
        println!(
            "first save: {:.1} ms results={} bytes={}",
            start.elapsed().as_secs_f64() * 1e3,
            written.results,
            written.bytes
        );
        session
            .observe(graph, [(SUBJECT, 1)])
            .map_err(|e| format!("{e:?}"))?;
        let start = Instant::now();
        sessions.save(&mut repository, SAVED, &mut session)?;
        let written = sessions.written();
        println!(
            "save after one tick: {:.1} ms results={} bytes={}",
            start.elapsed().as_secs_f64() * 1e3,
            written.results,
            written.bytes
        );
        drop(session);
        let start = Instant::now();
        let found = sessions
            .open(&repository, SAVED, Sums, store, ASKED)
            .map_err(|e| format!("{e:?}"))?;
        let mut session = found.ok_or("nothing was saved")?;
        println!("resume: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        asked(&mut session, graph)
    })();
    fs::remove_dir_all(&directory)?;
    outcome
}
/// Many changes at the last tick, one occurrence each, and then one reading.
fn burst(session: &mut Session<Sums>, graph: &Graph<'_>, size: u64) -> Outcome<()> {
    for many in BURSTS.into_iter().filter(|many| *many <= size) {
        let (start, mut examined) = (Instant::now(), 0);
        for id in 1..=many {
            let trace = session.intervene(graph, last(session), id, Some(fresh()));
            said("burst", trace)?;
            examined += session.spent().logical.operations;
        }
        let each = start.elapsed().as_secs_f64() * 1e6 / many as f64;
        let start = Instant::now();
        said("burst", session.settle(graph))?;
        println!(
            "changes={many:<6} us_each={each:<9.2} examined_each={:<6.2} settle_ms={:.4} settle_examined={}",
            examined as f64 / many as f64,
            start.elapsed().as_secs_f64() * 1e3,
            session.spent().logical.operations,
        );
    }
    Ok(())
}
fn run(shape: &str, size: u64, ticks: u64) -> Outcome<()> {
    let (built, is_asked) = match shape {
        "chain" => (Shape::chain(size)?, false),
        "fan-in" => (Shape::fan_in(size)?, false),
        "fan-out" => (Shape::fan_out(size)?, false),
        "on-demand" => (Shape::apart(size)?, true),
        "resumed" | "burst" => (Shape::apart(size)?, false),
        other => return Err(format!("no shape called {other}").into()),
    };
    let mut store = Store::new();
    let first = commit(&store, &[], &built.edits)?;
    let tip = first.clone().admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let (before, start) = (Meter::live(), Instant::now());
    let mut session = said("new", Session::new(Sums, &graph, OPTIONS))?;
    if is_asked {
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
    }
    for _ in 0..ticks {
        said("observe", session.observe(&graph, [(SUBJECT, 1)]))?;
    }
    println!(
        "shape={shape} size={size} ticks={ticks} uses={} built_s={:.2} bytes_held={}",
        built.edges,
        start.elapsed().as_secs_f64(),
        Meter::live() - before,
    );
    match shape {
        "on-demand" => asked(&mut session, &graph),
        "resumed" => resumed(session, &first, &store, &graph),
        "burst" => {
            println!("-- computing with each change");
            burst(&mut session, &graph, size)?;
            println!("-- computing only what is asked for");
            session.change_options(|options| options.evaluation = Evaluation::OnDemand);
            burst(&mut session, &graph, size)
        }
        _ => {
            println!("-- every result has its provenance");
            changes(&mut session, &graph)?;
            println!("-- stopping where values stay the same");
            let is_skipping = said("skip", session.skip_provenance(&graph))?;
            println!("begin: {is_skipping}");
            changes(&mut session, &graph)
        }
    }
}
fn main() {
    let mut words = env::args().skip(1);
    let shape = words.next().unwrap_or_else(|| "chain".into());
    let mut size = |default| words.next().map_or(Ok(default), |n| n.parse::<u64>());
    let outcome = (|| run(&shape, size(1_000)?, size(TICKS)?))();
    if let Err(reason) = outcome {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}
