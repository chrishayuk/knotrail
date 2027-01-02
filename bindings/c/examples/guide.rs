//! The Rust side of docs/python.md. A test compares both with the text there.
use knotrail::{
    compute::*,
    ordered2::{Edit, *},
    pin,
    substitution::{trial, Panel, Proposal, Scope, Verdict},
    Id, Pin,
};
use std::{env, error::Error, path::Path, sync::Arc};

/// What the labels in the graph mean. In Python, `Graph` brings this along.
struct Arithmetic;
impl Operations for Arithmetic {
    type Value = f64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        pin(b"the arithmetic of the guide 1")
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_be_bytes())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let is_missing = call.node.record.label == "Input" && call.observed.is_none();
        Ok(is_missing
            .then_some(Wait::Observation)
            .into_iter()
            .collect())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Self::Error> {
        let given: Vec<_> = call.inputs.iter().filter_map(Input::value).collect();
        match (call.node.record.label, &given[..]) {
            ("Input", _) => call.observed.copied().ok_or("not given"),
            ("Number", _) => match call.node.record.get("value") {
                Some(Value::Float(value)) => Ok(value),
                _ => Err("no number"),
            },
            ("Add", [a, b]) => Ok(*a + *b),
            ("Multiply", [a, b]) => Ok(*a * *b),
            _ => Err("unknown"),
        }
    }
}
/// Keeps every bit of a value.
struct Bits;
impl Codec for Bits {
    type Value = f64;
    /// The name that the C library gives its own codec, which writes the same bytes.
    fn version(&self) -> Pin {
        pin(b"the bytes themselves")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_be_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_be_bytes(bytes.try_into().ok()?))
    }
}
fn number(id: Id, value: f64) -> Result<Edit, knotrail::Error> {
    let body = Body::new("Number", 1, &[("value", Value::Float(value))])?;
    Ok(Edit::PutNode(id, body))
}
fn operation(id: Id, label: &str) -> Result<Edit, knotrail::Error> {
    Ok(Edit::PutNode(id, Body::new(label, 1, &[])?))
}
/// The operands of an operation, in order. Each is the ID of a use and what it reads.
fn operands(id: Id, uses: [(Id, Id); 2]) -> Result<Edit, knotrail::Error> {
    let row = uses.map(|(id, target)| {
        Ok(EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new("OPERAND", 1, &[])?,
        })
    });
    let row = row.into_iter().collect::<Result<_, knotrail::Error>>()?;
    Ok(Edit::SetRow(id, row))
}
/// How many operations the last call examined and ran.
fn work(session: &Session<Arithmetic>, trace: &Trace) -> String {
    let examined = session.spent().logical.operations;
    format!("examined {examined}, ran {}", trace.ran())
}
fn shown(status: &Option<Status<'_, f64>>) -> String {
    match status {
        Some(Status::Value(value)) => format!("{value:?}"),
        _ => "nothing".into(),
    }
}
const CAPACITY: u64 = 1 << 30;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = env::args().nth(1).ok_or("name a directory")?;
    let directory = Path::new(&directory);

    let [x, three, times, seven, y] = [1, 2, 3, 4, 5];
    let edits = [
        operation(x, "Input")?,
        number(three, 3.0)?,
        operation(times, "Multiply")?,
        number(seven, 7.0)?,
        operation(y, "Add")?,
        operands(times, [(1, three), (2, x)])?,
        operands(y, [(3, times), (4, seven)])?,
    ];
    let mut store = Store::new();
    let first = commit(&store, &[], &edits)?;
    let tip = first.clone().admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let mut session = Session::new(Arithmetic, &graph, Options::DEFAULT)?;
    let trace = session.observe(&graph, [(x, 10.0)])?;
    println!("{:?}", session.value(0, y).ok_or("waits")?);
    println!("{}", work(&session, &trace));

    let trace = session.intervene(&graph, 0, x, Some(20.0))?;
    println!("{:?}", session.value(0, y).ok_or("waits")?);
    println!("{}", work(&session, &trace));

    let swapped = commit(&store, &[tip], &[operands(y, [(4, seven), (3, times)])?])?;
    let swapped_tip = swapped.clone().admit(&mut store)?;
    let trace = session.revise(&Graph::open(&store, swapped_tip)?)?;
    println!("{:?}", session.value(0, y).ok_or("waits")?);
    println!("{}", work(&session, &trace));

    let eight = commit(&store, &[swapped_tip], &[number(seven, 8.0)?])?;
    let tip = eight.clone().admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let trace = session.revise(&graph)?;
    println!("{:?}", session.value(0, y).ok_or("waits")?);
    println!("{}", work(&session, &trace));

    session.observe(&graph, [(x, 1.0)])?;
    session.observe(&graph, [(x, 2.0)])?;
    session.intervene(&graph, 1, x, Some(5.0))?;
    let values: Vec<_> = (0..session.ticks())
        .filter_map(|tick| session.value(tick, y))
        .collect();
    println!("{values:?}");
    session.intervene(&graph, 1, x, None)?;
    println!("{:?}", session.value(1, y).ok_or("waits")?);

    session.probe(|probe| {
        probe.intervene(&graph, 0, x, Some(100.0))?;
        println!("{:?}", probe.value(0, y).unwrap_or(&f64::NAN));
        println!("{}", probe.effects().len());
        Ok::<_, Refusal<_>>(())
    })?;
    println!("{:?}", session.value(0, y).ok_or("waits")?);

    let mut published = Repository::create(&directory.join("graph"), Durability::Device)?;
    for commit in [&first, &swapped, &eight] {
        published.publish("main", commit, &[])?;
    }
    let sessions = Sessions::of(&mut published, Bits, CAPACITY)?;
    sessions.save(&mut published, "main", &mut session)?;

    let mut repository = Repository::open(&directory.join("graph"), Durability::Device)?;
    let mut store = repository.load(Verify::Now)?;
    let sessions = Arc::new(Sessions::of(&mut repository, Bits, CAPACITY)?);
    let session = sessions.open(&repository, "main", Arithmetic, &store, Options::DEFAULT)?;
    let mut session = session.ok_or("no history of that name")?;
    let graph = Graph::open(&store, session.revision())?;
    let trace = session.demand(&graph, 2, [y])?;
    println!("{:?}", session.value(2, y).ok_or("waits")?);
    println!("ran {}", trace.ran());
    session.settle(&graph)?;

    // x * x + 2 in place of 3 * x.
    let [square, two] = [6, 7];
    let edits = [
        operation(square, "Multiply")?,
        number(two, 2.0)?,
        operation(times, "Add")?,
        operands(square, [(5, x), (6, x)])?,
        operands(times, [(7, square), (8, two)])?,
    ];
    let panel = Panel {
        operations: || Arithmetic,
        options: Options::DEFAULT,
        observations: vec![vec![(x, 1.0)], vec![(x, 2.0)]],
        scope: Scope::Graph,
        watched: [times].into(),
        needed: 2,
        from: 0,
    };
    let proposal = Proposal {
        original: session.revision(),
        region: &[times].into(),
        edits: &edits,
    };
    let tried = trial(&mut store, proposal, &panel)?;
    let verdict = match tried.verdict() {
        Verdict::Accepted => "same",
        _ => "something else",
    };
    println!("{verdict}, cases: {}", panel.observations.len());

    let candidate = Graph::open(&store, tried.receipt.candidate)?;
    session.probe(|probe| {
        probe.revise(&candidate)?;
        let found = probe
            .effects()
            .into_iter()
            .find(|effect| effect.node == times);
        if let Some(effect) = found {
            let (before, after) = (shown(&effect.before), shown(&effect.after));
            println!("tick {}: {before} would be {after}", effect.tick);
        }
        Ok::<_, Refusal<_>>(())
    })?;
    Ok(())
}
