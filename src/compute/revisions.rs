//! Which commit each tick runs on.
use crate::{
    ordered2::{Graph, Lookups},
    snapshot::{Error, Pin},
};
use std::ops::Deref;

/// One commit per tick, and last the one for the tick still to come.
#[derive(Clone)]
pub(super) struct Revisions(Vec<Pin>);
impl Revisions {
    /// The same commit at every tick.
    pub fn fixed(pin: Pin, ticks: u64) -> Self {
        Self((0..=ticks).map(|_| pin).collect())
    }
    /// The commit that the next tick will run on.
    pub fn tip(&self) -> Pin {
        *self.0.last().expect("never empty")
    }
    pub fn at(&self, tick: u64) -> Option<Pin> {
        self.0.get(usize::try_from(tick).ok()?).copied()
    }
    pub fn set(&mut self, tick: u64, pin: Pin) {
        self.0[tick as usize] = pin;
    }
    /// Let the tick after the next one start from the same commit.
    pub fn extend(&mut self) {
        self.0.push(self.tip());
    }
    /// Keep this many ticks and the one after them.
    pub fn truncate(&mut self, ticks: u64) {
        self.0.truncate(ticks as usize + 1);
    }
}
/// The graph at each tick. One graph is already open, usually the only one.
pub(super) struct Graphs<'r, 'g> {
    open: Lookups<'g>,
    pub revisions: &'r Revisions,
}
impl<'r, 'g> Graphs<'r, 'g> {
    pub fn new(open: Graph<'g>, revisions: &'r Revisions) -> Self {
        Self {
            open: Lookups::new(open),
            revisions,
        }
    }
    pub fn at(&self, tick: u64) -> Result<Opened<'_, 'g>, Error> {
        self.open(self.revisions.at(tick).ok_or(Error::Missing)?)
    }
    pub fn open(&self, pin: Pin) -> Result<Opened<'_, 'g>, Error> {
        let open = self.open.graph();
        Ok(match pin == open.commit() {
            true => Opened::Shared(&self.open),
            false => Opened::Own(Box::new(Lookups::new(Graph::open(open.store(), pin)?))),
        })
    }
}
/// A graph to read from, shared with other readers if it is the open one.
pub(super) enum Opened<'r, 'g> {
    Shared(&'r Lookups<'g>),
    Own(Box<Lookups<'g>>),
}
impl<'g> Deref for Opened<'_, 'g> {
    type Target = Lookups<'g>;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Shared(lookups) => lookups,
            Self::Own(lookups) => lookups,
        }
    }
}
