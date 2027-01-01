//! Operations that somebody needs again after a session had them.
use crate::{
    compute::{
        operation::{Call, Dependence, Methods, Topic, Wait},
        Evolve, Operations,
    },
    ordered2::{Edit, Occurrence, Outgoing},
    Id, Pin,
};

/// The operations of a caller who needs them again afterwards. All of a trait has to be
/// here: what is left out would answer as by default.
pub(super) struct Borrowed<'o, O>(pub(super) &'o O);
impl<O: Operations> Operations for Borrowed<'_, O> {
    type Value = O::Value;
    type Error = O::Error;
    fn version(&self) -> Pin {
        self.0.version()
    }
    fn numerics(&self) -> Option<Pin> {
        self.0.numerics()
    }
    fn methods(&self) -> Option<&dyn Methods> {
        self.0.methods()
    }
    fn run(&self, call: Call<'_, O::Value>) -> Result<O::Value, O::Error> {
        self.0.run(call)
    }
    fn identity(&self, value: &O::Value) -> Pin {
        self.0.identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.0.delay(edge)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        self.0.is_candidate(edge)
    }
    fn select(&self, call: &Call<'_, O::Value>) -> Result<Vec<Id>, O::Error> {
        self.0.select(call)
    }
    fn waits(&self, call: &Call<'_, O::Value>) -> Result<Vec<Wait>, O::Error> {
        self.0.waits(call)
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.0.accepts_pending(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.0.dependence(edge, target)
    }
    fn topics(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Vec<Topic> {
        self.0.topics(node, uses)
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        self.0.watches(node)
    }
    fn cost(&self, call: &Call<'_, O::Value>) -> u64 {
        self.0.cost(call)
    }
    fn size(&self, value: &O::Value) -> usize {
        self.0.size(value)
    }
}
impl<O: Evolve> Evolve for Borrowed<'_, O> {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.0.is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &O::Value) -> Vec<Edit> {
        self.0.edits(node, value)
    }
}
