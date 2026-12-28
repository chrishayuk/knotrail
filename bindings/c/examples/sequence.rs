//! The sequence of the goal 4 acceptance test on a small water supply, straight
//! on the engine. `bindings/python/tests/sequence.py` does the same through the
//! C boundary, and both must print the same bytes.
//!
//! sequence warm DIRECTORY           the first steps, then save
//! sequence resume DIRECTORY         the others, after a restart
//! sequence cold DIRECTORY N COMMIT  step N from nothing, then the others
use knotrail::{
    compute::{Outcome as Event, *},
    ordered2::{Edit as Change, *},
    pin, Id, Pin,
};
use std::{
    env,
    error::Error,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
};

type Outcome<T> = Result<T, Box<dyn Error>>;
const OPTIONS: Options = Options {
    operations: 1 << 20,
    remembered: 1 << 24,
    ..Options::DEFAULT
};
/// Steps before the restart.
const FIRST: usize = 8;
/// The most bytes of results that are kept.
const ROOM: u64 = 1 << 30;
const NOWHERE: &str = "a cold run keeps nothing";
const NODES: std::ops::RangeInclusive<Id> = 1..=9;
const STOPS: f64 = 1e6;

#[derive(Default)]
struct Supply {
    stop: Arc<AtomicBool>,
}
fn number(record: &Record<'_>, name: &str) -> f64 {
    match record.get(name) {
        Some(Value::Float(number)) => number,
        _ => 0.0,
    }
}
/// The inputs in order, each times its weight. Looks at all of them, as the
/// boundary does.
fn weighted(call: &Call<'_, f64>) -> f64 {
    let inputs = call.inputs.iter();
    let inputs = inputs.filter_map(|i| i.value().map(|value| value * i.edge.weight));
    inputs.fold(0.0, |sum, value| sum + value)
}
const METHOD: &[u8] = b"left to right, binary64";
impl Methods for Supply {
    fn name(&self) -> Pin {
        pin(METHOD)
    }
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin> {
        (node.record.label == "Sum").then(|| pin(METHOD))
    }
}
impl Operations for Supply {
    type Value = f64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        pin(b"water supply 1")
    }
    fn methods(&self) -> Option<&dyn Methods> {
        Some(self)
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == "BEFORE").into()
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == "RESERVE"
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            "AMOUNT" => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, Self::Error> {
        let is_short = weighted(call) < number(&call.node.record, "least");
        let mut candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        // One is enough, the first in the row.
        let first = candidates.next().filter(|_| is_short);
        Ok(first.map(|i| i.edge.id).into_iter().collect())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let _ = weighted(call);
        Ok(
            match call.node.record.label == "Approval" && call.observed.is_none() {
                true => vec![Wait::Observation],
                false => vec![],
            },
        )
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Self::Error> {
        let (sum, record) = (weighted(&call), &call.node.record);
        let observed = call.observed.copied();
        match record.label {
            "Source" => match observed.unwrap_or(number(record, "usual")) {
                STOPS => {
                    self.stop.store(true, Relaxed);
                    Ok(0.0)
                }
                flow if flow < 0.0 => Err("ValueError"),
                flow => Ok(flow),
            },
            "Capped" => {
                let most = number(record, "most");
                Ok(if sum > most { most } else { sum })
            }
            "Approval" => Ok(sum + observed.unwrap_or(0.0)),
            _ => Ok(sum),
        }
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    /// The name that the C library gives its own codec, which writes the same
    /// bytes. Under another one neither would find the results of the other.
    fn version(&self) -> Pin {
        pin(b"the bytes themselves")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn declared(id: Id, label: &str, numbers: &[(&str, f64)]) -> Outcome<Change> {
    let numbers = numbers.iter().map(|(name, v)| (*name, Value::Float(*v)));
    let numbers: Vec<_> = numbers.collect();
    Ok(Change::PutNode(id, Body::new(label, 1, &numbers)?))
}
fn used(id: Id, target: Id, label: &str, weight: f64) -> Outcome<EdgeDecl> {
    let body = Body::new(label, 1, &[])?;
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body,
    })
}
fn first_graph() -> Outcome<Vec<Change>> {
    Ok(vec![
        declared(1, "Source", &[("usual", 0.1)])?,
        declared(2, "Source", &[("usual", 0.2)])?,
        declared(3, "Source", &[("usual", 0.7)])?,
        declared(4, "Sum", &[])?,
        declared(5, "Capped", &[("most", 0.5)])?,
        declared(6, "Tank", &[])?,
        declared(7, "District", &[("least", 0.6)])?,
        declared(8, "Approval", &[])?,
        declared(9, "Bill", &[])?,
        // Two identical connections to one source.
        Change::SetRow(
            4,
            vec![
                used(10, 1, "USES", 1.1)?,
                used(11, 1, "USES", 1.1)?,
                used(12, 2, "USES", 3.0)?,
            ],
        ),
        Change::SetRow(5, vec![used(13, 4, "USES", 1.0)?]),
        Change::SetRow(
            6,
            vec![used(14, 6, "BEFORE", 0.9)?, used(15, 4, "USES", 0.3)?],
        ),
        Change::SetRow(
            7,
            vec![used(16, 5, "AMOUNT", 1.0)?, used(17, 3, "RESERVE", 1.0)?],
        ),
        Change::SetRow(8, vec![used(18, 7, "USES", 1.0)?]),
        Change::SetRow(
            9,
            vec![used(19, 8, "USES", 2.0)?, used(20, 6, "BEFORE", 1.0)?],
        ),
    ])
}
enum Step {
    Observe(Vec<(Id, f64)>),
    Edit(Vec<Change>),
    Intervene(u64, Id, Option<f64>),
    Return,
}
fn steps() -> Outcome<Vec<Step>> {
    use Step::*;
    Ok(vec![
        Observe(vec![]),
        // Shows only in the tank, and there only from now on.
        Edit(vec![Change::ReplaceEdge(used(14, 6, "BEFORE", 0.8)?)]),
        Observe(vec![(1, 0.3), (8, 1.0)]),
        // One of two identical connections, behind the cap.
        Edit(vec![Change::ReplaceEdge(used(11, 1, "USES", 1.3)?)]),
        // Now the reserve is not needed any more, and later it is again.
        Edit(vec![declared(5, "Capped", &[("most", 0.65)])?]),
        Observe(vec![(1, -1.0)]),
        Observe(vec![(1, 0.01), (2, 0.02)]),
        Intervene(1, 4, Some(0.123)),
        Observe(vec![(2, STOPS)]),
        Observe(vec![(2, 0.4), (3, 0.9), (8, 0.0)]),
        Intervene(1, 4, None),
        Edit(vec![
            Change::InsertEdge(9, 0, used(21, 4, "USES", -0.0)?),
            Change::RemoveEdge(10),
        ]),
        Observe(vec![(3, 5e-324)]),
        Return,
        Observe(vec![(1, 0.3)]),
    ])
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Outcome<Pin> {
    let mut pin = Pin::default();
    for (at, byte) in pin.iter_mut().enumerate() {
        let digits = text.get(2 * at..2 * at + 2).ok_or("too short")?;
        *byte = u8::from_str_radix(digits, 16)?;
    }
    Ok(pin)
}
struct Program {
    repository: Option<Repository>,
    store: Store<'static>,
    first: Pin,
}
impl Program {
    fn new(directory: &Path, mode: &str) -> Outcome<Self> {
        let path = directory.join("graphs");
        let mut repository = match mode {
            "warm" => Repository::create(&path, Durability::Device)?,
            _ => Repository::open(&path, Durability::Device)?,
        };
        let mut store = repository.load(Verify::Now)?;
        let commit = commit(&store, &[], &first_graph()?)?;
        if mode == "warm" {
            repository.publish("main", &commit, &[])?;
        }
        let first = commit.admit(&mut store)?;
        let repository = (mode != "cold").then_some(repository);
        Ok(Self {
            repository,
            store,
            first,
        })
    }
    fn commit(&mut self, parent: Pin, edits: &[Change]) -> Outcome<Pin> {
        let commit = commit(&self.store, &[parent], edits)?;
        if let Some(repository) = &mut self.repository {
            repository.publish("main", &commit, &[])?;
        }
        Ok(commit.admit(&mut self.store)?)
    }
    fn session(&self, commit: Pin) -> Outcome<Session<Supply>> {
        let graph = Graph::open(&self.store, commit)?;
        let operations = Supply::default();
        let options = options(&operations);
        Ok(Session::new(operations, &graph, options)?)
    }
    fn take(&mut self, session: &mut Session<Supply>, number: usize, step: Step) -> Outcome<()> {
        let mut commit = session.revision();
        match &step {
            Step::Edit(edits) => commit = self.commit(commit, edits)?,
            Step::Return => commit = self.first,
            _ => {}
        }
        let graph = Graph::open(&self.store, commit)?;
        session.operations().stop.store(false, Relaxed);
        println!("step {number}");
        let outcome = match step {
            Step::Observe(values) => session.observe(&graph, values),
            Step::Edit(_) | Step::Return => session.revise(&graph),
            Step::Intervene(tick, node, value) => session.intervene(&graph, tick, node, value),
        };
        match outcome {
            Ok(trace) => events(&trace),
            Err(Refusal::Operation { node, tick, error }) => {
                println!("refused {node} at {tick}: {error}")
            }
            Err(Refusal::Stopped) => println!("stopped"),
            Err(refusal) => return Err(refusal.into()),
        }
        show(session);
        Ok(())
    }
}
fn options(operations: &Supply) -> Options {
    let stop = operations.stop.clone();
    Options {
        budget: Budget {
            stop: Some(Arc::new(move || stop.load(Relaxed))),
            ..Budget::UNLIMITED
        },
        ..OPTIONS
    }
}
fn events(trace: &Trace) {
    for (tick, node, outcome) in trace.events() {
        let name = match outcome {
            Event::Ran(_) => "ran",
            Event::SameCause(_) => "same_cause",
            Event::NewProvenance(_) => "new_provenance",
            Event::Unread(_) => "unread",
            Event::Remembered(_) => "remembered",
            Event::Recalled(_) => "recalled",
            Event::Replaced(_) => "replaced",
            Event::Suspended(_) => "suspended",
            Event::NotExamined => "not_examined",
            _ => "other",
        };
        println!("trace {tick} {node} {name}");
    }
}
fn show(session: &Session<Supply>) {
    println!("commit {}", hex(&session.revision()));
    for tick in 0..session.ticks() {
        for node in NODES {
            let status = match session.status(tick, node) {
                Some(Status::Value(value)) => hex(&value.to_le_bytes()),
                Some(Status::Pending(waits)) => waits
                    .iter()
                    .map(|wait| match wait {
                        Wait::Observation => "observation".into(),
                        Wait::Use(id) => id.to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                Some(Status::Lost) => "lost".into(),
                None => "unknown".into(),
            };
            let cause = session.cause(tick, node).unwrap_or_default();
            let provenance = session.provenance(tick, node).unwrap_or_default();
            println!(
                "{tick} {node} {status} {} {}",
                hex(&cause),
                hex(&provenance)
            );
        }
    }
}
fn main() -> Outcome<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let directory = Path::new(&arguments[1]);
    let mut steps = steps()?.into_iter().enumerate();
    let mode = arguments[0].as_str();
    match mode {
        "warm" => {
            let mut program = Program::new(directory, mode)?;
            let mut session = program.session(program.first)?;
            for (number, step) in steps.take(FIRST) {
                program.take(&mut session, number, step)?;
            }
            let repository = program.repository.as_mut().ok_or(NOWHERE)?;
            let sessions = Sessions::of(repository, Bits, ROOM)?;
            sessions.save(repository, "supply", &mut session)?;
        }
        "resume" => {
            let mut program = Program::new(directory, mode)?;
            let operations = Supply::default();
            let options = options(&operations);
            let repository = program.repository.as_mut().ok_or(NOWHERE)?;
            let sessions = Arc::new(Sessions::of(repository, Bits, ROOM)?);
            let session =
                sessions.open(repository, "supply", operations, &program.store, options)?;
            let mut session = session.ok_or("nothing was saved")?;
            let graph = Graph::open(&program.store, session.revision())?;
            events(&session.settle(&graph)?);
            show(&session);
            for (number, step) in steps.skip(FIRST) {
                program.take(&mut session, number, step)?;
            }
        }
        _ => {
            let last: usize = arguments[2].parse()?;
            let commit = unhex(&arguments[3])?;
            let mut program = Program::new(directory, mode)?;
            let mut session = program.session(commit)?;
            {
                let graph = Graph::open(&program.store, commit)?;
                // Only what was supplied counts here. The commit has the edits.
                for (_, step) in steps.by_ref().take(last + 1) {
                    session.operations().stop.store(false, Relaxed);
                    match step {
                        Step::Observe(values) => _ = session.observe(&graph, values),
                        Step::Intervene(tick, node, value) => {
                            session.intervene(&graph, tick, node, value)?;
                        }
                        _ => {}
                    }
                }
            }
            println!("step {last}");
            show(&session);
            for (number, step) in steps {
                program.take(&mut session, number, step)?;
            }
        }
    }
    Ok(())
}
