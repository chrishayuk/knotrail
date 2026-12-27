//! Another past of an evolution whose graphs lose and regain an occurrence
//! and change the delay of a use, against a run from nothing.
//!
//! A correction of an early tick derives every later graph again. An engine
//! that follows such a change only as far as it must can stop too early where
//! the graphs themselves differ from tick to tick: an occurrence that is gone
//! at one tick and back at a later one, a use that reads further back than
//! before, a call that was refused halfway. Every corrected course here must
//! equal an evolution that was given the corrected text from the start.
use knotrail::{
    compute::{Call, Evaluation, Evolution, Evolve, Input, Operations, Options},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Id, Pin},
};
use knotrail_qualify::Dice;

const TOKEN: Id = 1;
const TOTAL: Id = 2;
const SCALED: Id = 3;
const LEARNER: Id = 4;
/// Removed by one lesson and put back by another.
const EXTRA: Id = 5;
/// Reads the weighed total one, two or three ticks ago.
const ECHO: Id = 6;
const ALL: [Id; 6] = [TOKEN, TOTAL, SCALED, LEARNER, EXTRA, ECHO];
const GIVEN: &str = "Token";
const SUM: &str = "Sum";
const LEARNS: &str = "Learner";
const READS: &str = "READS";
const AGO: &str = "ago";
/// A lesson is one of this many, with two flags above it.
const LESSONS: u64 = 8;
const HAS_EXTRA: u64 = 8;
const TURNED: u64 = 16;
const TOKENS: usize = 6;
const SEEDS: u64 = 60;
const CORRECTIONS: usize = 6;
/// Too few operations for any correction.
const TOO_FEW: usize = 2;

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
fn put(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).expect("a label"))
}
fn weighed(weight: u64) -> Edit {
    Edit::SetRow(SCALED, vec![edge(31, TOTAL, weight, 0)])
}
fn echo(ago: u64) -> Edit {
    Edit::SetRow(ECHO, vec![edge(61, SCALED, 1, ago)])
}
fn learner(has_extra: bool) -> Edit {
    let mut row = vec![
        edge(41, SCALED, 1, 0),
        edge(42, LEARNER, 1, 1),
        edge(43, ECHO, 1, 0),
    ];
    if has_extra {
        row.push(edge(44, EXTRA, 1, 0));
    }
    Edit::SetRow(LEARNER, row)
}
fn extra() -> [Edit; 2] {
    let row = vec![edge(51, SCALED, 1, 0), edge(52, TOKEN, 1, 0)];
    [put(EXTRA, SUM), Edit::SetRow(EXTRA, row)]
}
fn first() -> Vec<Edit> {
    let labels = [
        (TOKEN, GIVEN),
        (TOTAL, SUM),
        (SCALED, SUM),
        (LEARNER, LEARNS),
        (ECHO, SUM),
    ];
    let mut edits: Vec<Edit> = labels
        .into_iter()
        .map(|(id, label)| put(id, label))
        .collect();
    let total = vec![edge(21, TOKEN, 1, 0), edge(22, TOTAL, 1, 1)];
    edits.extend([Edit::SetRow(TOTAL, total), weighed(1), echo(1)]);
    edits.extend(extra());
    edits.push(learner(true));
    edits
}
struct Pupil;
impl Operations for Pupil {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        pin(b"another past with changes")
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
        let weighted =
            |input: &Input<'_, u64>| Some((input.edge.weight as u64).wrapping_mul(*input.value()?));
        let sum = call.inputs.iter().filter_map(weighted);
        let sum = sum.fold(0u64, u64::wrapping_add);
        match call.node.record.label {
            GIVEN => call.observed.copied().ok_or("no token came".into()),
            SUM => Ok(sum),
            LEARNS => {
                let own = call
                    .inputs
                    .iter()
                    .find(|input| input.edge.target == LEARNER);
                // Before the first tick the first graph holds, which has it.
                let had = own
                    .and_then(Input::value)
                    .is_none_or(|before| before & HAS_EXTRA != 0);
                let lesson = sum % LESSONS;
                let has = match lesson {
                    2 => false,
                    3 => true,
                    _ => had,
                };
                let flags = u64::from(has) * HAS_EXTRA + u64::from(has != had) * TURNED;
                Ok(lesson + flags)
            }
            other => Err(format!("nothing is known about {other}")),
        }
    }
}
impl Evolve for Pupil {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARNS
    }
    fn edits(&self, _: &Occurrence<'_>, lesson: &u64) -> Vec<Edit> {
        let turned = lesson & TURNED != 0;
        match (lesson % LESSONS, turned) {
            (0, _) => vec![weighed(1)],
            (1, _) => vec![weighed(2)],
            (2, true) => vec![
                learner(false),
                Edit::SetRow(EXTRA, vec![]),
                Edit::RemoveNode(EXTRA),
            ],
            (3, true) => extra().into_iter().chain([learner(true)]).collect(),
            (4, _) => vec![echo(2)],
            (5, _) => vec![echo(1)],
            (6, _) => vec![echo(3)],
            _ => vec![],
        }
    }
}
fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
fn begin(options: Options) -> Check<(Store<'static>, Evolution<Pupil>)> {
    let mut store = Store::new();
    let root = commit(&store, &[], &first()).map_err(said)?;
    let root = root.admit(&mut store).map_err(said)?;
    let graph = Graph::open(&store, root).map_err(said)?;
    let evolution = Evolution::new(Pupil, &graph, options).map_err(said)?;
    Ok((store, evolution))
}
fn learn(tokens: &[u64], options: Options) -> Check<(Store<'static>, Evolution<Pupil>)> {
    let (mut store, mut evolution) = begin(options)?;
    for token in tokens {
        evolution
            .observe(&mut store, [(TOKEN, *token)])
            .map_err(said)?;
    }
    Ok((store, evolution))
}
/// Every value and the graph of every tick, as somebody sees them who asks.
type Seen = Vec<(Option<Pin>, [Option<u64>; 6])>;
fn seen(evolution: &mut Evolution<Pupil>, store: &Store<'_>, ticks: usize) -> Check<Seen> {
    evolution.settle(store).map_err(said)?;
    let session = evolution.session();
    let at = |tick: u64| {
        let values = ALL.map(|id| session.value(tick, id).copied());
        (session.revision_at(tick), values)
    };
    Ok((0..ticks as u64).map(at).collect())
}
fn same(what: &str, found: &Seen, expected: &Seen) -> Check<()> {
    let differs = found.iter().zip(expected).position(|(a, b)| a != b);
    match differs {
        None => Ok(()),
        Some(tick) => Err(format!(
            "{what}: tick {tick} is {:?} and from nothing {:?}",
            found[tick], expected[tick]
        )),
    }
}
/// Learn a text, correct it several times and compare each time with a run of
/// the corrected text from nothing. Returns how many graphs had no extra
/// occurrence and how many delays there were, so that a test can tell whether
/// the texts reach what it is about.
fn course(seed: u64, options: &Options, refuses: bool) -> Check<[usize; 2]> {
    let enough = options.operations;
    let mut dice = Dice(seed);
    let ticks = 20 + dice.below(30);
    let mut tokens: Vec<u64> = (0..ticks).map(|_| dice.below(TOKENS) as u64).collect();
    let (mut store, mut evolution) = learn(&tokens, options.clone())?;
    let mut reached = [0; 2];
    for round in 0..CORRECTIONS {
        let (at, token) = (dice.below(ticks), dice.below(TOKENS) as u64 + 10);
        if refuses {
            let before = seen(&mut evolution, &store, ticks)?;
            evolution.change_options(|options| options.operations = TOO_FEW);
            let refused = evolution.intervene(&mut store, at as u64, TOKEN, Some(token));
            evolution.change_options(|options| options.operations = enough);
            if refused.is_ok() {
                return Err(format!("round {round}: {TOO_FEW} operations were enough"));
            }
            let after = seen(&mut evolution, &store, ticks)?;
            same(&format!("round {round}, after a refusal"), &after, &before)?;
        }
        tokens[at] = token;
        let corrected = evolution.intervene(&mut store, at as u64, TOKEN, Some(token));
        corrected.map_err(said)?;
        let found = seen(&mut evolution, &store, ticks)?;
        let (cold_store, mut cold) = learn(&tokens, Options::DEFAULT)?;
        let expected = seen(&mut cold, &cold_store, ticks)?;
        same(
            &format!("round {round}, token {token} at {at}"),
            &found,
            &expected,
        )?;
        reached[0] += found
            .iter()
            .filter(|(_, values)| values[4].is_none())
            .count();
        let lessons = found.iter().filter_map(|(_, values)| values[3]);
        reached[1] += lessons
            .filter(|lesson| [4, 6].contains(&(lesson % LESSONS)))
            .count();
    }
    Ok(reached)
}
fn every_seed(options: &Options, refuses: bool) {
    let (mut wrong, mut reached) = (vec![], [0; 2]);
    for seed in 1..=SEEDS {
        match course(seed, options, refuses) {
            Ok(found) => reached = [reached[0] + found[0], reached[1] + found[1]],
            Err(error) => wrong.push(format!("seed {seed}: {error}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Otherwise the texts do not lead where this test wants to look.
    assert!(
        reached[0] > 100,
        "{} ticks without the occurrence",
        reached[0]
    );
    assert!(reached[1] > 100, "{} lessons of a longer delay", reached[1]);
}
const ON_DEMAND: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};
#[test]
fn another_past_is_that_of_a_run_from_nothing() {
    every_seed(&Options::DEFAULT, false);
}
#[test]
fn another_past_on_demand_is_that_of_a_run_from_nothing() {
    every_seed(&ON_DEMAND, false);
}
#[test]
fn another_past_after_a_refused_one_is_that_of_a_run_from_nothing() {
    every_seed(&Options::DEFAULT, true);
    every_seed(&ON_DEMAND, true);
}
