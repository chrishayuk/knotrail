//! Operations that learn and choose what they read. Shared by the tests of limits.
use crate::learning::{Blown, Toy, LEARNED};
use knotrail::{compute::*, ordered2::*, Id, Pin};

/// Learns like [`Toy`], and chooses a third of the uses by what the others say. With anything
/// but zero every result is wrong by that much.
pub struct Chooses(pub Toy, pub f64);
fn is_chosen(edge: Id) -> bool {
    edge % 3 == 1
}
impl Operations for Chooses {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.0.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        self.0.dependence(edge, node)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.0.identity(value)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        is_chosen(edge.id)
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let pick = (sum.abs() * 8.0) as u64;
        let ids = call.inputs.iter().map(|input| input.edge.id);
        let is_picked = |id: &Id| is_chosen(*id) && (pick + id / 10).is_multiple_of(2);
        Ok(ids.filter(is_picked).collect())
    }
    /// One of two learned occurrences waits now and then, and so may its readers.
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let waits = call.node.id >= LEARNED && (sum.abs() * 8.0) as u64 % 5 == 1;
        Ok(waits.then_some(Wait::Observation).into_iter().collect())
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.id.is_multiple_of(2)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        let value = self.0.run(call)?;
        Ok(match self.1 == 0.0 {
            true => value,
            false => value + self.1,
        })
    }
}
impl Evolve for Chooses {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.0.is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.0.edits(node, value)
    }
}
