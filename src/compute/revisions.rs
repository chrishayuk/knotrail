//! Which commit each tick runs on.
use crate::{
    ordered2::Graph,
    snapshot::{Error, Pin},
};
use std::ops::Range;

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
    /// Ticks in a range that share a commit, as start, end and commit.
    pub fn spans(&self, ticks: Range<u64>) -> Vec<(u64, u64, Pin)> {
        let mut spans: Vec<(u64, u64, Pin)> = vec![];
        let pins = self.0.iter().skip(ticks.start as usize);
        for (tick, pin) in ticks.zip(pins) {
            match spans.last_mut().filter(|(.., last)| last == pin) {
                Some((_, end, _)) => *end = tick + 1,
                None => spans.push((tick, tick + 1, *pin)),
            }
        }
        spans
    }
}
/// The graph at each tick. One graph is already open, usually the only one.
#[derive(Clone, Copy)]
pub(super) struct Graphs<'r, 'g> {
    pub open: Graph<'g>,
    pub revisions: &'r Revisions,
}
impl<'g> Graphs<'_, 'g> {
    pub fn at(&self, tick: u64) -> Result<Graph<'g>, Error> {
        self.open(self.revisions.at(tick).ok_or(Error::Missing)?)
    }
    pub fn open(&self, pin: Pin) -> Result<Graph<'g>, Error> {
        match pin == self.open.commit() {
            true => Ok(self.open),
            false => Graph::open(self.open.store(), pin),
        }
    }
}
