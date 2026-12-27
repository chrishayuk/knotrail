//! A small learner in the shape of the one on TinyStories, made so that what
//! the engine keeps in doubt decides its values.
//!
//! One token comes at each tick. Unlike a language model it has an operation
//! that never depends on the token, one whose only change is a weight on its
//! use, one that nobody reads, one that reads only an earlier tick, a watcher
//! of a topic, ticks that teach nothing and lessons that take an earlier one
//! back.
use knotrail::{
    compute::{Call, Codec, Dependence, Evolve, Operations, Topic},
    ordered2::{Body, EdgeDecl, Edit, Occurrence, Outgoing, Value},
    pin, Id, Pin,
};
use knotrail_qualify::expect::Tally;
use std::sync::Arc;

pub const TOKEN: Id = 1;
pub const FIXED: Id = 2;
pub const SCALED: Id = 3;
pub const MIXED: Id = 4;
pub const BEFORE: Id = 5;
pub const SCORE: Id = 6;
pub const FLAG: Id = 7;
pub const WATCH: Id = 8;
pub const LEARNER: Id = 9;
/// Only there once a lesson has added it.
pub const NOTE: Id = 10;
/// Reads nothing of its own tick.
pub const ECHO: Id = 11;

pub const AGO: &str = "ago";
const READS: &str = "READS";
const GIVEN: &str = "Token";
const CONSTANT: &str = "Fixed";
const SUM: &str = "Sum";
const FLAGGED: &str = "Flag";
const WATCHES: &str = "Watch";
const LEARNS: &str = "Learner";
/// What the operation without inputs gives.
pub const SEVEN: u64 = 7;
/// A lesson is the learner's result, below this.
pub const LESSONS: u64 = 8;

pub fn raised() -> Topic {
    Topic::new("flag", b"raised")
}
fn body(label: &str) -> Body {
    Body::new(label, 1, &[]).expect("a label")
}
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
fn scaled(by: u64) -> Edit {
    Edit::SetRow(SCALED, vec![edge(31, FIXED, by, 0)])
}
fn before(back: u64) -> Edit {
    Edit::SetRow(
        BEFORE,
        vec![edge(51, MIXED, 1, back), edge(52, TOKEN, 1, 0)],
    )
}
fn score(gains: [u64; 2]) -> Edit {
    let row = vec![edge(61, MIXED, gains[0], 0), edge(62, BEFORE, gains[1], 0)];
    Edit::SetRow(SCORE, row)
}
fn reads_token(owner: Id, use_id: Id, reads: bool) -> Edit {
    let row = if reads {
        vec![edge(use_id, TOKEN, 1, 0)]
    } else {
        vec![]
    };
    Edit::SetRow(owner, row)
}
/// The graph before anything is learned.
pub fn first() -> Vec<Edit> {
    let labels = [
        (TOKEN, GIVEN),
        (FIXED, CONSTANT),
        (SCALED, SUM),
        (MIXED, SUM),
        (BEFORE, SUM),
        (SCORE, SUM),
        (FLAG, FLAGGED),
        (WATCH, WATCHES),
        (LEARNER, LEARNS),
        (ECHO, SUM),
    ];
    let mut edits: Vec<Edit> = labels
        .into_iter()
        .map(|(id, label)| Edit::PutNode(id, body(label)))
        .collect();
    let mixed = vec![edge(41, TOKEN, 1, 0), edge(42, SCALED, 1, 0)];
    let learner = vec![edge(91, TOKEN, 1, 0), edge(92, SCORE, 1, 1)];
    edits.extend([
        scaled(1),
        Edit::SetRow(MIXED, mixed),
        before(1),
        score([1, 1]),
        Edit::SetRow(LEARNER, learner),
        Edit::SetRow(ECHO, vec![edge(111, SCORE, 1, 1)]),
    ]);
    edits
}
/// What a lesson changes for the next tick. Two of eight change nothing, and
/// each of the others has one that takes it back.
fn taught(lesson: u64) -> Vec<Edit> {
    let note = |reads| {
        vec![
            reads_token(FLAG, 71, reads),
            Edit::PutNode(NOTE, body(SUM)),
            reads_token(NOTE, 101, reads),
        ]
    };
    match lesson {
        2 => vec![scaled(2)],
        3 => vec![scaled(1)],
        4 => vec![score([2, 1]), before(2)],
        5 => vec![score([1, 1]), before(1)],
        6 => note(true),
        7 => note(false),
        _ => vec![],
    }
}
#[derive(Clone)]
pub struct Pupil {
    /// Counts every run.
    pub tally: Arc<Tally>,
}
impl Operations for Pupil {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [9; 32]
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
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn topics(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Vec<Topic> {
        match node.record.label == FLAGGED && !uses.is_empty() {
            true => vec![raised()],
            false => vec![],
        }
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        match node.record.label == WATCHES {
            true => vec![raised()],
            false => vec![],
        }
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        self.tally.count();
        let weighted = |input: &knotrail::compute::Input<'_, u64>| {
            Some(input.edge.weight as u64 * input.value()?)
        };
        let sum: u64 = call.inputs.iter().filter_map(weighted).sum();
        match call.node.record.label {
            GIVEN => call.observed.copied().ok_or("no token came".into()),
            CONSTANT => Ok(SEVEN),
            SUM | FLAGGED => Ok(sum),
            LEARNS => Ok(sum % LESSONS),
            WATCHES => Ok(call.found(&raised()).map_or(0, |found| found.len() as u64)),
            other => Err(format!("nothing is known about {other}")),
        }
    }
}
impl Evolve for Pupil {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARNS
    }
    fn edits(&self, _: &Occurrence<'_>, lesson: &u64) -> Vec<Edit> {
        taught(*lesson)
    }
}
/// Eight bytes for each value.
pub struct Bytes;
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
