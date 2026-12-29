//! An evolution from the evidence of another one, without what has no place any more.
//!
//! An observation cannot be taken out of a log. If the graphs that are right have no place
//! for it, the evolution that has it stays as it is, and another one begins from the rest.
//! See `docs/doubted-learning.md`, point L6.
use super::{following, remake::refused, Fact, Log, Unmade, Unread};
use crate::{
    compute::{
        Codec, Evolution, Evolve, Misplaced, NoPlace, Operations, Options, Place, Refusal, Session,
        Supply,
    },
    ordered2::{Graph, Store},
    Error, Id, Pin,
};
use std::collections::{BTreeMap, BTreeSet};

/// An evolution, and what has no place in it.
type Rest<O> = (Evolution<O>, Vec<Misplaced>);
/// The entries whose evidence still stands at the end of a log.
#[derive(Default)]
struct Standing {
    /// That of each tick.
    observed: Vec<usize>,
    replaced: BTreeMap<Place, usize>,
    withdrawn: BTreeSet<Place>,
}
impl Log {
    /// Whether nothing vouches for the graphs of this log, in the repository that it is from.
    pub(in crate::compute) fn is_doubtful(&self) -> bool {
        self.doubted == u64::MAX
    }
    /// The number of the entry with what was supplied for an occurrence at a tick, and the
    /// value as the codec wrote it. None if the log has none, or if a replacement was taken
    /// back. An observation that was withdrawn is still there.
    ///
    /// With this whatever is [misplaced](crate::compute::Relearned::misplaced) can be looked
    /// at and kept elsewhere.
    pub fn supplied(
        &self,
        tick: u64,
        node: Id,
        supply: Supply,
    ) -> Result<Option<(u64, &[u8])>, Unread> {
        let standing = self.standing()?;
        let entry = match supply {
            Supply::Observation => {
                let index = usize::try_from(tick).ok();
                index.and_then(|index| standing.observed.get(index))
            }
            Supply::Replacement => standing.replaced.get(&(tick, node)),
        };
        let Some(entry) = entry.map(|at| &self.entries[*at]) else {
            return Ok(None);
        };
        let value = match entry.fact()? {
            Fact::Observe { values, .. } => {
                let mut values = values.into_iter();
                values.find(|(id, _)| *id == node).map(|(_, value)| value)
            }
            Fact::Replace { value, .. } => value,
            _ => None,
        };
        Ok(value.map(|value| (entry.number(), value)))
    }
    fn standing(&self) -> Result<Standing, Unread> {
        let mut standing = Standing::default();
        for (at, entry) in self.entries.iter().enumerate() {
            match entry.fact()? {
                Fact::Observe { tick, .. } if tick == standing.observed.len() as u64 => {
                    standing.observed.push(at);
                }
                Fact::Observe { .. } => {
                    let entry = entry.number();
                    return Err(Unread::Damaged { entry });
                }
                Fact::Replace { tick, node, value } => {
                    match value {
                        Some(_) => standing.replaced.insert((tick, node), at),
                        None => standing.replaced.remove(&(tick, node)),
                    };
                }
                Fact::Withdraw { tick, node } => _ = standing.withdrawn.insert((tick, node)),
                Fact::Reinstate { tick, node } => _ = standing.withdrawn.remove(&(tick, node)),
                Fact::ObserveLate { .. } => {
                    let (entry, kind) = (entry.number(), entry.kind());
                    return Err(Unread::Unsupported { entry, kind });
                }
                // These supply nothing. Every kind is here, so that a new one is not left out.
                Fact::Begin(_)
                | Fact::Revise { .. }
                | Fact::Rebase { .. }
                | Fact::Contract(_)
                | Fact::Checkpoint { .. }
                | Fact::Verified(_) => {}
            }
        }
        Ok(standing)
    }
    /// Tell another evolution the same, on the commit that this one last started from, and
    /// leave out all that has no place in the graphs that come out. Returns that too.
    ///
    /// The corrections of a tick follow right after it. So each graph is learned from all
    /// that stands before it, and the new log can be followed like any other. What has no
    /// place is heard by nobody, so leaving it out strands nothing else.
    pub(in crate::compute) fn without_misplaced<O, C>(
        &self,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        options: Options,
    ) -> Result<Rest<O>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        let standing = self.standing()?;
        let base = self.last_rebase(self.entries.len())?;
        let (from, base) = base.unwrap_or((0, self.entries[0].commit()));
        let graph = Graph::named(store, base).map_err(|e| refused(from)(e.into()))?;
        let mut evolution = Evolution::new(ops, &graph, options).map_err(refused(from))?;
        let mut misplaced = vec![];
        for (tick, at) in (0..).zip(&standing.observed) {
            let number = self.entries[*at].number();
            let failed = |e: Error| refused(number)(e.into());
            let stop = evolution.options().budget.stop.as_ref();
            if stop.is_some_and(|stop| stop()) {
                return Err(refused(number)(Refusal::Stopped));
            }
            let Fact::Observe { values, .. } = self.entries[*at].fact()? else {
                return Err(Unread::Damaged { entry: number }.into());
            };
            let places = (tick, Id::MIN)..=(tick, Id::MAX);
            let replaced = standing.replaced.range(places.clone());
            let (mut observed, mut corrected, mut absent) = (vec![], vec![], BTreeSet::new());
            {
                let graph = Graph::named(store, evolution.session().revision()).map_err(failed)?;
                let mut has_place = |node, supply| -> Result<bool, Unmade<O::Error>> {
                    let is_there = graph.occurrence(node).map_err(failed)?.is_some();
                    if !is_there {
                        absent.insert(node);
                        misplaced.push(Misplaced {
                            tick,
                            node,
                            supply,
                            reason: NoPlace::NoOccurrence,
                        });
                    }
                    Ok(is_there)
                };
                for (node, value) in values {
                    if has_place(node, Supply::Observation)? {
                        let value = codec.decode(value);
                        observed.push((node, value.ok_or(Unmade::Value { entry: number })?));
                    }
                }
                for ((_, node), at) in replaced {
                    if has_place(*node, Supply::Replacement)? {
                        let entry = self.entries[*at].number();
                        let Fact::Replace { value, .. } = self.entries[*at].fact()? else {
                            return Err(Unread::Damaged { entry }.into());
                        };
                        let value = value.and_then(|value| codec.decode(value));
                        corrected.push((entry, *node, value.ok_or(Unmade::Value { entry })?));
                    }
                }
            }
            let told = evolution.observe(store, observed);
            told.map_err(refused(number))?;
            for (entry, node, value) in corrected {
                let told = evolution.intervene(store, tick, node, Some(value));
                told.map_err(refused(entry))?;
            }
            // The withdrawal of an observation goes with it.
            let withdrawn = standing.withdrawn.range(places).map(|(_, node)| *node);
            for node in withdrawn.filter(|node| !absent.contains(node)) {
                let told = evolution.withdraw(store, tick, node);
                told.map_err(refused(number))?;
            }
        }
        Ok((evolution, misplaced))
    }
}
/// The digest of the first entry that a session gets if it is saved under this name.
pub(in crate::compute) fn first_entry<O, C>(
    lineage: Pin,
    name: &str,
    codec: &C,
    session: &Session<O>,
) -> Result<Pin, Error>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    let begin = super::Begin {
        lineage,
        subject: session.subject(),
        name: name.into(),
        contract: crate::compute::ExecutionContract::of(session.operations(), codec),
    };
    Ok(following(&begin, session, None)?.digest())
}
