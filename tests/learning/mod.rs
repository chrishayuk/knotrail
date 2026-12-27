//! Operations that edit the graph they run on. Shared by the tests of learning.
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub const SOURCE: &str = "Source";
const SUM: &str = "Sum";
/// Reads itself one tick back and counts.
const COUNT: &str = "Count";
/// Proposes edits. Its first input decides which.
const LEARNER: &str = "Learner";
const BIAS: &str = "bias";
const DELAY: &str = "delay";
/// Occurrences that learners create, change and remove.
pub const LEARNED: u64 = 100;
pub const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};

#[derive(Debug, PartialEq)]
pub struct Blown;
#[derive(Default)]
pub struct Toy {
    pub runs: AtomicUsize,
    pub broken: AtomicU64,
    /// Uses that depend on a value alone, by the low bits of their ID.
    pub values: u64,
}
pub fn body(label: &str, bias: f64) -> Body {
    Body::new(label, 1, &[(BIAS, Value::Float(bias))]).unwrap()
}
pub fn wire(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new("READS", 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
impl Operations for Toy {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    /// Depends on the declaration, which learning can change between ticks.
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        match self.values >> (edge.id % 64) & 1 == 1 && node.record.label != COUNT {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn identity(&self, v: &f64) -> Pin {
        Sha256::digest(v.to_bits().to_le_bytes()).into()
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if self.broken.load(Ordering::Relaxed) == call.node.id {
            return Err(Blown);
        }
        let Some(Value::Float(bias)) = call.node.record.get(BIAS) else {
            return Err(Blown);
        };
        let sum = call
            .inputs
            .iter()
            .fold(bias, |sum, input| match input.read() {
                Read::Value(v) => sum + input.edge.weight * v,
                // A tick before the target existed must be told apart from zero.
                Read::BeforeStart => sum + 0.125,
                Read::Blocked | Read::Pending => sum,
            });
        Ok(match call.node.record.label {
            SOURCE => call.observed.copied().unwrap_or(bias),
            COUNT => sum + 1.0,
            _ => sum,
        })
    }
}
impl Evolve for Toy {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARNER
    }
    /// Learner L owns occurrence LEARNED + L and use 10 * (LEARNED + L), and
    /// adjusts the first use of the sum below itself.
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let (own, edge) = (LEARNED + node.id, 10 * (LEARNED + node.id));
        let choice = (value.abs() * 8.0) as u64 % 7;
        match choice {
            0 => vec![],
            1 | 2 => vec![
                Edit::PutNode(own, body(SUM, *value)),
                Edit::SetRow(own, vec![wire(edge, 1, 0.5, choice)]),
            ],
            // A learned occurrence that reads a delayed learned one.
            3 => vec![
                Edit::PutNode(own, body(COUNT, 0.0)),
                Edit::SetRow(own, vec![wire(edge, own, 1.0, 1)]),
            ],
            // Learning can create a learner.
            4 => vec![
                Edit::PutNode(
                    own,
                    body(if node.id < LEARNED { LEARNER } else { SUM }, *value),
                ),
                Edit::SetRow(own, vec![wire(edge, 2, 1.0, 0)]),
            ],
            // Everything that reads the total sees this a tick later.
            5 => vec![Edit::PutNode(TOTAL, body(SUM, *value))],
            _ => vec![
                Edit::PutNode(own, body(SOURCE, *value)),
                Edit::SetRow(own, vec![]),
                Edit::SetRow(READER, vec![wire(9, own, 1.0, 3), wire(8, TOTAL, 1.0, 0)]),
            ],
        }
    }
}
const TOTAL: u64 = 5;
pub const READER: u64 = 6;

/// 1 and 2 are sources, 3 counts, 4 and 7 learn, 5 sums, 6 reads 5 and
/// whatever a learner points it at, and 8 reads 6 two ticks back.
pub fn base(extra: f64) -> Vec<Edit> {
    let nodes = [
        (1, SOURCE, 0.25),
        (2, SOURCE, 0.5),
        (3, COUNT, 0.0),
        (4, LEARNER, 0.0),
        (5, SUM, extra),
        (6, SUM, 0.0),
        (7, LEARNER, 0.25),
        (8, SUM, 0.0),
    ];
    let rows = [
        (3, vec![wire(1, 3, 1.0, 1)]),
        (4, vec![wire(2, 1, 1.0, 0)]),
        (5, vec![wire(3, 1, 0.3, 0), wire(4, 2, 0.3, 0)]),
        (6, vec![wire(8, 5, 1.0, 0)]),
        (7, vec![wire(5, 2, 1.0, 0), wire(6, 8, 0.125, 1)]),
        (8, vec![wire(7, 6, 1.0, 2)]),
    ];
    let puts = nodes.map(|(id, label, bias)| Edit::PutNode(id, body(label, bias)));
    let rows = rows.map(|(id, row)| Edit::SetRow(id, row));
    puts.into_iter().chain(rows).collect()
}
pub fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    let commit = commit(store, parents, edits).unwrap();
    commit.admit(store).unwrap()
}
