//! A next-word table that learns while it runs. Each word it hears adds to the
//! graph, a corrected word is unlearned, and a restart learns nothing twice.
//!
//! cargo run --example learning --features compute,sqlite
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Archive, Call, Codec, Dependence, Evolution, Evolve, Input, Operations, Options},
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Verify,
    },
    Error as GraphError, Id, Pin,
};
use std::{env, fs, path::Path, process, sync::Arc};
use support::{finish, Outcome};

const WORDS: [&str; 6] = ["the", "cat", "sat", "on", "mat", "dog"];
const HEARD: Id = 1;
const LEARNER: Id = 2;
const GUESS: Id = 3;
/// Occurrence of the first word. The others follow.
const FIRST_WORD: Id = 10;
/// Uses of a word start here, in blocks with one place per word that follows.
const FIRST_LINK: Id = 1_000;

const INPUT: &str = "Input";
const LEARN: &str = "Learn";
const PREDICT: &str = "Predict";
const WORD: &str = "Word";
/// Reads the word heard now.
const NOW: &str = "NOW";
/// Reads the word heard one tick ago.
const BEFORE: &str = "BEFORE";
/// Reads a word's table if that word was heard.
const LOOKS_UP: &str = "LOOKS_UP";
/// Counts how often one word followed another, as its weight.
const FOLLOWED_BY: &str = "FOLLOWED_BY";

const MAIN: &str = "main";
const SAVED: &str = "words";
const LIMITS: Options = Options {
    operations: 1_000,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

/// Words and counts: one word heard, or those that follow a word.
type Words = Vec<(Id, f64)>;
struct Table;
impl Table {
    fn heard(call: &Call<'_, Words>, role: &str) -> Option<Id> {
        let input = call.inputs.iter().find(|i| i.edge.record.label == role)?;
        input.value()?.first().map(|(word, _)| *word)
    }
}
impl Operations for Table {
    type Value = Words;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &Words) -> Pin {
        knotrail::pin(&Bits.encode(value))
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    /// Safe here because a value is everything a reader could see.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    /// Nothing ever reads through a count. It only has to be there.
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        matches!(edge.record.label, LOOKS_UP | FOLLOWED_BY)
    }
    fn select(&self, call: &Call<'_, Words>) -> Result<Vec<Id>, String> {
        let word = match call.node.record.label {
            PREDICT => Self::heard(call, NOW),
            LEARN => Self::heard(call, BEFORE),
            _ => None,
        };
        let uses = call.inputs.iter().map(|i| i.edge);
        let found = uses.filter(|e| Some(e.target) == word && e.record.label == LOOKS_UP);
        Ok(found.map(|e| e.id).collect())
    }
    fn run(&self, call: Call<'_, Words>) -> Result<Words, String> {
        let table = || {
            let mut inputs = call.inputs.iter();
            let found = inputs.find(|i| i.edge.record.label == LOOKS_UP && i.value().is_some());
            found.and_then(Input::value).cloned().unwrap_or_default()
        };
        match call.node.record.label {
            INPUT => call.observed.cloned().ok_or("nothing was heard".into()),
            WORD => {
                let counts = call.inputs.iter();
                Ok(counts.map(|i| (i.edge.target, i.edge.weight)).collect())
            }
            PREDICT => {
                let best = table().into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
                Ok(best.into_iter().collect())
            }
            // The pair just heard and how often it was heard before.
            LEARN => Ok(
                match (Self::heard(&call, BEFORE), Self::heard(&call, NOW)) {
                    (Some(before), Some(now)) => {
                        let known = table().into_iter().find(|(word, _)| *word == now);
                        vec![(before, 1.0), (now, known.map_or(0.0, |(_, count)| count))]
                    }
                    _ => vec![],
                },
            ),
            label => Err(format!("unknown operation {label}")),
        }
    }
}
impl Evolve for Table {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARN
    }
    fn edits(&self, _: &Occurrence<'_>, value: &Words) -> Vec<Edit> {
        let [(before, _), (now, count)] = value[..] else {
            return vec![];
        };
        let block = (before - FIRST_WORD) * WORDS.len() as u64;
        let id = FIRST_LINK + block + (now - FIRST_WORD);
        let Ok(edge) = link(id, now, count + 1.0, FOLLOWED_BY) else {
            return vec![];
        };
        vec![match count > 0.0 {
            true => Edit::ReplaceEdge(edge),
            false => Edit::InsertEdge(before, 0, edge),
        }]
    }
}
/// How results are saved.
struct Bits;
const ENTRY: usize = 16;
impl Codec for Bits {
    type Value = Words;
    fn version(&self) -> Pin {
        knotrail::pin(b"words, little endian")
    }
    fn encode(&self, value: &Words) -> Vec<u8> {
        let entry = |(word, count): &(Id, f64)| [word.to_le_bytes(), count.to_le_bytes()];
        value.iter().flat_map(entry).flatten().collect()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Words> {
        let entry = |entry: &[u8]| {
            let (word, count) = entry.split_at_checked(ENTRY / 2)?;
            let count = f64::from_le_bytes(count.try_into().ok()?);
            Some((Id::from_le_bytes(word.try_into().ok()?), count))
        };
        bytes.chunks(ENTRY).map(entry).collect()
    }
}

fn link(id: Id, target: Id, weight: f64, role: &str) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role, 1, &[])?,
    })
}
fn words() -> impl Iterator<Item = Id> {
    (FIRST_WORD..).take(WORDS.len())
}
fn empty_table() -> Result<Vec<Edit>, GraphError> {
    let mut edits = vec![];
    for (id, label) in [(HEARD, INPUT), (LEARNER, LEARN), (GUESS, PREDICT)] {
        edits.push(Edit::PutNode(id, Body::new(label, 1, &[])?));
    }
    for id in words() {
        edits.push(Edit::PutNode(id, Body::new(WORD, 1, &[])?));
    }
    let mut last = 0;
    let mut add = |target, role| {
        last += 1;
        link(last, target, 1.0, role)
    };
    let mut learner = vec![add(HEARD, NOW)?, add(HEARD, BEFORE)?];
    let mut guess = vec![add(HEARD, NOW)?];
    for id in words() {
        learner.push(add(id, LOOKS_UP)?);
        guess.push(add(id, LOOKS_UP)?);
    }
    edits.push(Edit::SetRow(LEARNER, learner));
    edits.push(Edit::SetRow(GUESS, guess));
    Ok(edits)
}
fn word(text: &str) -> Outcome<Words> {
    let known = words().zip(WORDS).find(|(_, word)| *word == text);
    let (id, _) = known.ok_or_else(|| format!("unknown word {text}"))?;
    Ok(vec![(id, 1.0)])
}
/// The word expected after the one heard at a tick.
fn guess(evolution: &Evolution<Table>, tick: u64) -> Option<&'static str> {
    let (id, _) = evolution.session().value(tick, GUESS)?.first()?;
    WORDS.get((id - FIRST_WORD) as usize).copied()
}
fn run(dir: &Path) -> Outcome<()> {
    let mut repo = Repository::create(&dir.join("graph"), Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let first = commit(&store, &[], &empty_table()?)?;
    repo.publish(MAIN, &first, &[])?;
    let first = first.admit(&mut store)?;

    let mut evolution = Evolution::new(Table, &Graph::open(&store, first)?, LIMITS)?;
    let mut learned = 0;
    for text in "the cat sat on the mat the cat the".split(' ') {
        let evolved = evolution.observe(&mut store, [(HEARD, word(text)?)])?;
        learned += evolved.commits.len();
    }
    let last = evolution.session().ticks() - 1;
    println!("learned {learned} commits");
    println!("after 'the' it expects {:?}", guess(&evolution, last));
    assert_eq!(guess(&evolution, last), Some("cat"));

    // The second and the eighth word were misheard. Correct them, and every
    // later graph is learned again.
    let tip = evolution.session().revision();
    for tick in [1, 7] {
        evolution.intervene(&mut store, tick, HEARD, Some(word("dog")?))?;
    }
    println!("corrected, it expects {:?}", guess(&evolution, last));
    assert_eq!(guess(&evolution, last), Some("dog"));
    assert_ne!(evolution.session().revision(), tip);

    let open = || Archive::open(&dir.join("results"), Bits, 1 << 20);
    open()?.save_evolution(SAVED, &evolution)?;
    let tip = evolution.session().revision();
    drop((evolution, store));

    // Only the first commit was published. The rest follows from the evidence.
    let mut store = repo.load(Verify::Now)?;
    let resumed = Arc::new(open()?).resume_evolution(SAVED, Table, &mut store, LIMITS);
    let (mut evolution, evolved) = resumed?.ok_or("nothing was saved")?;
    let trace = evolution.demand(&store, last, [GUESS])?;
    println!(
        "after a restart it expects {:?} and ran {} operations",
        guess(&evolution, last),
        evolved.trace.ran() + trace.ran()
    );
    assert_eq!(evolution.session().revision(), tip);
    assert_eq!(evolved.trace.ran() + trace.ran(), 0);
    Ok(())
}
fn main() {
    let dir = env::temp_dir().join(format!("knotrail-learning-{}", process::id()));
    finish((|| {
        fs::create_dir(&dir)?;
        let outcome = run(&dir);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
