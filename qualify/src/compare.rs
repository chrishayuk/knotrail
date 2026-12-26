//! Finding out where a contender is wrong.
use crate::truth::Truth;
use knotrail::{
    compute::{Operations, Probe, Session},
    snapshot::{Id, Pin},
};
use std::{collections::BTreeSet, fmt};

/// Who computed a result. The plain run is what they are compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contender {
    /// The session that stops early.
    Early,
    /// The session that follows everything.
    Full,
    /// The session from nothing.
    Cold,
}
/// What is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Other bytes than those of a plain run, or a result too many or too few.
    Value,
    /// Another cause than in a cold run.
    Cause,
    /// Another provenance than in a cold run.
    Provenance,
    /// The bytes changed and [`Operations::identity`] did not.
    Identity,
    /// The effects of a probe are not the results that changed.
    Effects,
    /// The engine's own [`Session::check`] names this operation.
    Check,
    /// The session follows every change to the end again.
    NoLongerStops,
    /// The change was refused, or not, against what a plain run says.
    Refusal(String),
    /// It did not do what the consumer expected.
    Expectation(String),
}
/// Something wrong after a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The step by its number, from zero.
    pub step: usize,
    /// Its name.
    pub name: String,
    /// Whose result is wrong.
    pub contender: Contender,
    /// The operation, if it is about one.
    pub node: Option<Id>,
    /// What is wrong with it.
    pub what: What,
}
impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { step, name, .. } = self;
        write!(f, "step {step} ({name}), {:?}", self.contender)?;
        if let Some(node) = self.node {
            write!(f, ", operation {node}")?;
        }
        write!(f, ": {:?}", self.what)
    }
}

/// What can be seen of a result.
pub(crate) trait Look<O: Operations> {
    fn value(&self, id: Id) -> Option<&O::Value>;
    fn cause(&self, id: Id) -> Option<Pin>;
    fn provenance(&self, id: Id) -> Option<Pin>;
}
macro_rules! look {
    ($engine:ty) => {
        impl<O: Operations> Look<O> for $engine {
            fn value(&self, id: Id) -> Option<&O::Value> {
                self.value(0, id)
            }
            fn cause(&self, id: Id) -> Option<Pin> {
                self.cause(0, id)
            }
            fn provenance(&self, id: Id) -> Option<Pin> {
                self.provenance(0, id)
            }
        }
    };
}
look!(Session<O>);
look!(Probe<'_, O>);

/// Differences from the truth, and how many results were compared.
#[derive(Default)]
pub(crate) struct Compared {
    pub values: u64,
    pub causes: u64,
    pub provenances: u64,
    pub wrong: Vec<(Id, What)>,
}
/// Compare every result. `gone` lists operations that may have gone away.
/// Provenance that is not kept is left out, if that is allowed.
pub(crate) fn compare<O: Operations>(
    seen: &impl Look<O>,
    truth: &Truth<O>,
    gone: impl IntoIterator<Item = Id>,
    may_skip: bool,
    encode: impl Fn(&O::Value) -> Vec<u8>,
) -> Compared {
    let mut out = Compared::default();
    for (id, bytes) in &truth.bytes {
        let id = *id;
        out.values += 1;
        if seen.value(id).map(&encode).as_ref() != Some(bytes) {
            out.wrong.push((id, What::Value));
        }
        out.causes += 1;
        if seen.cause(id) != truth.cold.cause(0, id) {
            out.wrong.push((id, What::Cause));
        }
        match seen.provenance(id) {
            None if may_skip => {}
            provenance => {
                out.provenances += 1;
                if provenance != truth.cold.provenance(0, id) {
                    out.wrong.push((id, What::Provenance));
                }
            }
        }
    }
    for id in gone {
        if !truth.bytes.contains_key(&id) && seen.value(id).is_some() {
            out.wrong.push((id, What::Value));
        }
    }
    out
}
/// Operations whose bytes differ between two states, those that came or went
/// included.
pub(crate) fn changed<O: Operations>(before: &Truth<O>, after: &Truth<O>) -> BTreeSet<Id> {
    let ids = before.bytes.keys().chain(after.bytes.keys());
    let differs = |id: &&Id| before.bytes.get(id) != after.bytes.get(id);
    ids.filter(differs).copied().collect()
}
