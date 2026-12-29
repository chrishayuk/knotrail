//! Commits that a repository lacks and that the log of an evolution makes again.
//!
//! v0.9.0 saved an evolution that was rebased on a commit it had learned itself without
//! what that commit builds on. Nothing in such a file is wrong, and the evidence is
//! whole. A commit is named by all that it holds, so none can be made that is another one.
use super::{
    remake::{making, refused, Compared, Start},
    Log, Unmade, Unread,
};
use crate::{
    compute::{
        operation::{Call, Dependence, Methods, Topic, Wait},
        Budget, Codec, Evolve, Operations, Options,
    },
    ordered2::{header::Header, Commit, Edit, Occurrence, Outgoing, Store},
    Error, Id, Pin,
};
use std::collections::{BTreeMap, HashSet};

/// The operations of a caller who needs them again afterwards. All of a trait has to be
/// here: what is left out would answer as by default.
struct Borrowed<'o, O>(&'o O);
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
impl Log {
    /// A commit that the store lacks and a base of this log builds on.
    ///
    /// This looks only at the bases and right below them. Every save writes all commits from
    /// the last base on, since a tick ran on each or it is the one for the next tick. So
    /// what v0.9.0 left out always ends right below a base.
    pub(in crate::compute) fn lacking<E>(
        &self,
        store: &Store<'_>,
    ) -> Result<Option<Pin>, Unmade<E>> {
        let bases = self.bases(self.entries.len())?;
        let mut seen = HashSet::new();
        for (entry, base, _) in bases {
            if !seen.insert(base) {
                continue;
            }
            let lacking = lacks_parent(store, base);
            if let Some(pin) = lacking.map_err(|e| refused(entry)(e.into()))? {
                return Ok(Some(pin));
            }
        }
        Ok(None)
    }
    /// The number of each entry with which the evolution started from a commit again, that
    /// commit, and how many commits it can have learned until then: no more than one at each
    /// tick, on each base.
    fn bases(&self, end: usize) -> Result<Vec<(u64, Pin, u64)>, Unread> {
        let mut bases: Vec<(u64, Pin, u64)> = vec![];
        for entry in &self.entries[1..end] {
            if let Some(base) = entry.base()? {
                let most = (bases.len() as u64 + 1) * entry.number();
                bases.push((entry.number(), base, most));
            }
        }
        Ok(bases)
    }
    /// Learn again what a base in this log builds on and the store lacks, and put it there.
    /// Returns those commits, or none if nothing is lacking.
    ///
    /// This follows the log up to the rebase, and runs what learning needs. What that spends
    /// is taken from the budget, so that one budget holds for the whole call.
    pub(in crate::compute) fn mend<O, C>(
        &self,
        end: usize,
        ops: &O,
        codec: &C,
        store: &mut Store<'_>,
        options: &Options,
        budget: &mut Budget,
    ) -> Result<Vec<Commit>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        let (mut made, mut known) = (vec![], HashSet::from([self.entries[0].commit()]));
        // One after the other, since a base can build on what was learned from another one.
        for (number, base, most) in self.bases(end)? {
            let failed = |e: Error| refused(number)(e.into());
            if lacks(store, base, most, &mut known)
                .map_err(failed)?
                .is_none()
            {
                continue;
            }
            // What differs on the way is not asked here. Only what is lacking counts.
            let (until, mut first) = (number as usize, None);
            let evolution = self.evolution_until(
                (until, Compared::Noted(&mut first)),
                &Start::default(),
                Borrowed(ops),
                codec,
                store,
                making(options, budget.clone()),
            )?;
            *budget = budget.after(&evolution.session().spent());
            made.extend(behind(evolution.learned(), store, base).map_err(failed)?);
            // If it still lacks something, that was learned by somebody else or by other
            // operations. Whatever needs it is refused as incomplete.
        }
        Ok(made)
    }
}
fn lacks_parent(store: &Store<'_>, base: Pin) -> Result<Option<Pin>, Error> {
    let load = |pin: Pin| match Header::load(store, &pin) {
        Ok(header) => Ok(Ok(header)),
        Err(Error::Missing | Error::Incomplete) => Ok(Err(pin)),
        Err(e) => Err(e),
    };
    let header = match load(base)? {
        Ok(header) => header,
        Err(pin) => return Ok(Some(pin)),
    };
    for parent in header.parents {
        if let Err(pin) = load(parent)? {
            return Ok(Some(pin));
        }
    }
    Ok(None)
}
/// The first commit found that the store lacks in the latest history of one. What is known
/// has all of its own. Learned commits have one parent, and what is further back than so many
/// was published.
fn lacks(
    store: &Store<'_>,
    base: Pin,
    most: u64,
    known: &mut HashSet<Pin>,
) -> Result<Option<Pin>, Error> {
    let (mut seen, mut next) = (HashSet::new(), vec![base]);
    while let Some(pin) = next.pop() {
        if seen.len() as u64 > most {
            break;
        }
        if known.contains(&pin) || !seen.insert(pin) {
            continue;
        }
        match Header::load(store, &pin) {
            Ok(header) => next.extend(header.parents),
            Err(Error::Missing | Error::Incomplete) => return Ok(Some(pin)),
            Err(e) => return Err(e),
        }
    }
    known.extend(seen);
    Ok(None)
}
/// Those of the learned commits that one builds on.
fn behind(learned: &[Commit], store: &Store<'_>, base: Pin) -> Result<Vec<Commit>, Error> {
    let by_pin: BTreeMap<Pin, &Commit> = learned.iter().map(|c| (c.pin(), c)).collect();
    let (mut found, mut seen) = (vec![], HashSet::new());
    let mut next = Header::load(store, &base)?.parents;
    while let Some(pin) = next.pop() {
        if let Some(commit) = by_pin.get(&pin).filter(|_| seen.insert(pin)) {
            next.extend(commit.parents());
            found.push((*commit).clone());
        }
    }
    Ok(found)
}
