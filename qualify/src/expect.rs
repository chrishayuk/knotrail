//! What an engine must have done, worked out without asking it.
//!
//! A comparison of values does not notice a result that is right by luck, an
//! operation that ran without need, or a count that the engine reports wrongly
//! about itself. These do: the operations count their own runs with a
//! [`Tally`], and a consumer that has a reference of its own gives every
//! place a [`key`] from the graph and the reference's values. An operation may
//! run only where a key is new, and equal causes must mean equal keys.
use knotrail::{
    compute::{Operations, Session},
    ordered2::{Graph, Outgoing, Record},
    snapshot::{pin, Error, Id, Pin},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

/// Runs, counted by the operations themselves in [`Operations::run`].
#[derive(Debug, Default)]
pub struct Tally(AtomicU64);
impl Tally {
    /// No runs yet.
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    /// One more run.
    pub fn count(&self) {
        self.0.fetch_add(1, Relaxed);
    }
    /// All runs so far.
    pub fn so_far(&self) -> u64 {
        self.0.load(Relaxed)
    }
}
/// What a use shows to its reader, as the reference knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Every bit of the value that the reader could take.
    Value(Vec<u8>),
    /// A tick before the first.
    BeforeStart,
    /// A candidate that was not selected.
    Blocked,
}
fn field(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
    out.push(tag);
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend(bytes);
}
fn declared(record: &Record<'_>) -> Vec<u8> {
    let mut out = vec![];
    field(&mut out, 0, record.label.as_bytes());
    field(&mut out, 1, &record.origin.to_le_bytes());
    for (name, value) in record.properties() {
        field(&mut out, 2, name.as_bytes());
        field(&mut out, 3, format!("{value:?}").as_bytes());
    }
    out
}
/// Names everything that the result of an occurrence at one tick can depend
/// on, if all its uses depend on values alone: its declaration, its row with
/// every weight and property, what each use shows, what was observed and what
/// it finds under the topics it watches.
///
/// The graph is read through `ordered2`. The values come from the caller's
/// reference, never from a session.
pub fn key(
    graph: &Graph<'_>,
    id: Id,
    observed: Option<&[u8]>,
    found: &[u8],
    shown: impl Fn(&Outgoing<'_>) -> Shown,
) -> Result<Pin, Error> {
    let mut out = vec![];
    field(&mut out, 0, &id.to_le_bytes());
    field(&mut out, 1, &declared(&graph.get(id)?.record));
    for edge in graph.row(id)?.uses() {
        let ends = [
            edge.id,
            edge.target,
            edge.port.into(),
            edge.weight.to_bits(),
        ];
        field(&mut out, 2, &ends.map(u64::to_le_bytes).concat());
        field(&mut out, 3, &declared(&edge.record));
        match shown(edge) {
            Shown::Value(bytes) => field(&mut out, 4, &bytes),
            Shown::BeforeStart => field(&mut out, 5, &[]),
            Shown::Blocked => field(&mut out, 6, &[]),
        }
    }
    if let Some(observed) = observed {
        field(&mut out, 7, observed);
    }
    field(&mut out, 8, found);
    Ok(pin(&out))
}
/// The keys of every place so far.
#[derive(Clone, Debug, Default)]
pub struct Expected {
    keys: BTreeMap<(u64, Id), Pin>,
    seen: BTreeSet<Pin>,
}
impl Expected {
    /// Note the key of a place. Returns whether no place ever had this key, so
    /// that its operation has to run. Otherwise a result is there to be found,
    /// as long as the engine or an archive still holds it.
    pub fn note(&mut self, tick: u64, node: Id, key: Pin) -> bool {
        self.keys.insert((tick, node), key);
        self.seen.insert(key)
    }
    /// The key of a place.
    pub fn at(&self, tick: u64, node: Id) -> Option<Pin> {
        self.keys.get(&(tick, node)).copied()
    }
    /// Forget the places from a tick on, before they get other keys. What was
    /// seen stays seen.
    pub fn cut(&mut self, tick: u64) {
        self.keys.retain(|place, _| place.0 < tick);
    }
    /// How many places there are.
    pub fn places(&self) -> usize {
        self.keys.len()
    }
    fn pairs<O: Operations>(
        &self,
        session: &Session<O>,
    ) -> impl Iterator<Item = ((u64, Id), Option<Pin>, Pin)> + '_ {
        let cause =
            move |(place, key): (&(u64, Id), &Pin)| (*place, session.cause(place.0, place.1), *key);
        self.keys.iter().map(cause).collect::<Vec<_>>().into_iter()
    }
    /// Places that have one cause and different keys, or no cause at all. A
    /// result of one would be taken for the other, so this is always a fault:
    /// the cause leaves out something that the result depends on.
    pub fn coarser<O: Operations>(&self, session: &Session<O>) -> Vec<String> {
        let mut by_cause: BTreeMap<Pin, ((u64, Id), Pin)> = BTreeMap::new();
        let mut wrong = vec![];
        for (place, cause, key) in self.pairs(session) {
            let Some(cause) = cause else {
                wrong.push(format!("{place:?} has no cause"));
                continue;
            };
            let (first, other) = *by_cause.entry(cause).or_insert((place, key));
            if other != key {
                wrong.push(format!(
                    "{first:?} and {place:?} have one cause and depend on different things"
                ));
            }
        }
        wrong
    }
    /// Places that have one key and different causes. Where every use depends
    /// on the value alone this is a fault too: the operation runs again
    /// although nothing that it reads is different.
    pub fn finer<O: Operations>(&self, session: &Session<O>) -> Vec<String> {
        let mut by_key: BTreeMap<Pin, ((u64, Id), Pin)> = BTreeMap::new();
        let mut wrong = vec![];
        for (place, cause, key) in self.pairs(session) {
            let Some(cause) = cause else { continue };
            let (first, other) = *by_key.entry(key).or_insert((place, cause));
            if other != cause {
                wrong.push(format!(
                    "{first:?} and {place:?} depend on the same and have different causes"
                ));
            }
        }
        wrong
    }
}
