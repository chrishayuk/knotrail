//! What a change to the past of an evolution costs, by the engine's own count.
//!
//! A correction at the first tick derives every later graph again. That is
//! work for each tick that follows, and no more: twice the ticks may take
//! about twice the reads. The values were right while the reads grew with the
//! square of the ticks, so nothing that compares values noticed, and neither
//! did the count of operations that ran. A clock would have, and a test
//! should not need one.
//!
//! The learner here keeps a total over all ticks and learns a weight from it
//! at every tick, so another first token changes every later value and graph.
//! The learner also reads its own lesson of the tick before, as learners do
//! that count how long an error has lasted. Without that the cost was linear.
use knotrail::{
    compute::{Call, Evolution, Evolve, Operations, Options, Spent},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Id, Pin},
};
use knotrail_qualify::Dice;

const TOKEN: Id = 1;
const TOTAL: Id = 2;
const SCALED: Id = 3;
const LEARNER: Id = 4;
const GIVEN: &str = "Token";
const SUM: &str = "Sum";
const LEARNS: &str = "Learner";
const READS: &str = "READS";
const AGO: &str = "ago";
/// The use whose weight is learned.
const WEIGHED: Id = 31;
/// Weights are from one to this.
const WEIGHTS: u64 = 5;
/// Tokens are below this.
const TOKENS: usize = 6;
/// A token that no text has.
const UNHEARD: u64 = 9;
const SEEDS: u64 = 4;
const SHORT: usize = 100;
/// Reads may grow this much faster than the ticks. Twice the ticks took 3.9
/// times the reads while the cost was that of the square.
const SLACK: f64 = 1.3;

type Check<T> = Result<T, String>;

fn edge(id: Id, target: Id, weight: u64, ago: u64) -> EdgeDecl {
    let body = Body::new(READS, 1, &[(AGO, Value::Uint(ago))]).expect("a use");
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: weight as f64,
        body,
    }
}
fn weighed(weight: u64) -> Edit {
    Edit::SetRow(SCALED, vec![edge(WEIGHED, TOTAL, weight, 0)])
}
fn first() -> Vec<Edit> {
    let labels = [
        (TOKEN, GIVEN),
        (TOTAL, SUM),
        (SCALED, SUM),
        (LEARNER, LEARNS),
    ];
    let put = |(id, label)| Edit::PutNode(id, Body::new(label, 1, &[]).expect("a label"));
    let mut edits: Vec<Edit> = labels.into_iter().map(put).collect();
    let total = vec![edge(21, TOKEN, 1, 0), edge(22, TOTAL, 1, 1)];
    edits.extend([
        Edit::SetRow(TOTAL, total),
        weighed(1),
        // The learner reads its own lesson of the tick before, so what a new
        // weight reaches goes on through every later tick.
        Edit::SetRow(
            LEARNER,
            vec![edge(41, SCALED, 1, 0), edge(42, LEARNER, 1, 1)],
        ),
    ]);
    edits
}
struct Pupil;
impl Operations for Pupil {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        pin(b"another past")
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(AGO) {
            Some(Value::Uint(ago)) => ago,
            _ => 0,
        }
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let weighted = |input: &knotrail::compute::Input<'_, u64>| {
            Some((input.edge.weight as u64).wrapping_mul(*input.value()?))
        };
        let sum = call.inputs.iter().filter_map(weighted);
        let sum = sum.fold(0u64, u64::wrapping_add);
        match call.node.record.label {
            GIVEN => call.observed.copied().ok_or("no token came".into()),
            SUM => Ok(sum),
            LEARNS => Ok(sum % WEIGHTS + 1),
            other => Err(format!("nothing is known about {other}")),
        }
    }
}
impl Evolve for Pupil {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARNS
    }
    fn edits(&self, _: &Occurrence<'_>, weight: &u64) -> Vec<Edit> {
        vec![weighed(*weight)]
    }
}
/// The total, the weighed total and the lesson of every tick, in one loop.
fn plain(tokens: &[u64]) -> Vec<[u64; 3]> {
    let (mut total, mut weight, mut lesson) = (0u64, 1u64, 0u64);
    let tick = |token: &u64| {
        total = total.wrapping_add(*token);
        let scaled = weight.wrapping_mul(total);
        // The first lesson has none before it.
        weight = scaled.wrapping_add(lesson) % WEIGHTS + 1;
        lesson = weight;
        [total, scaled, weight]
    };
    tokens.iter().map(tick).collect()
}
fn agrees(evolution: &Evolution<Pupil>, tokens: &[u64]) -> Check<()> {
    let session = evolution.session();
    for (at, expected) in plain(tokens).iter().enumerate() {
        let found = [TOTAL, SCALED, LEARNER].map(|id| session.value(at as u64, id).copied());
        if found != expected.map(Some) {
            return Err(format!(
                "tick {at} has {found:?}, the plain loop {expected:?}"
            ));
        }
    }
    Ok(())
}
/// Learn a text, then replace its first token. Returns what that one call
/// took and how many graphs it learned again.
fn another_past(seed: u64, ticks: usize) -> Check<(Spent, usize)> {
    let said = |error| format!("{error:?}");
    let mut dice = Dice(seed);
    let mut tokens: Vec<u64> = (0..ticks).map(|_| dice.below(TOKENS) as u64).collect();
    let mut store = Store::new();
    let root = commit(&store, &[], &first()).map_err(|e| format!("{e:?}"))?;
    let root = root.admit(&mut store).map_err(|e| format!("{e:?}"))?;
    let graph = Graph::open(&store, root).map_err(|e| format!("{e:?}"))?;
    let mut evolution = Evolution::new(Pupil, &graph, Options::DEFAULT).map_err(said)?;
    for token in &tokens {
        evolution
            .observe(&mut store, [(TOKEN, *token)])
            .map_err(said)?;
    }
    agrees(&evolution, &tokens)?;
    tokens[0] = UNHEARD;
    let corrected = evolution.intervene(&mut store, 0, TOKEN, Some(UNHEARD));
    let graphs = corrected.map_err(said)?.commits.len();
    let spent = evolution.session().spent();
    agrees(&evolution, &tokens)?;
    Ok((spent, graphs))
}
#[test]
fn another_past_costs_the_ticks_that_follow_and_not_their_square() {
    let mut wrong = vec![];
    for seed in 1..=SEEDS {
        let short = another_past(seed, SHORT).unwrap();
        let long = another_past(seed, 2 * SHORT).unwrap();
        // Otherwise the text teaches too little for this to show anything.
        assert!(short.1 * 2 > SHORT, "{} graphs in {SHORT} ticks", short.1);
        let (few, many) = (short.0.physical.reads, long.0.physical.reads);
        if many as f64 > 2.0 * SLACK * few as f64 {
            wrong.push(format!(
                "seed {seed}: {few} reads for {SHORT} ticks and {many} for twice as many"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
