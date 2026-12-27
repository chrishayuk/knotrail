//! Where the saved rows of a session no longer say what it says.
use super::stale::Stale;
use crate::Id;

/// Ticks of each occurrence at which something changed since the last save. A
/// change that was taken back stays in here, which costs time and no more.
#[derive(Default)]
pub(super) struct Dirty {
    /// The save that this counts from. None means that no row can be relied on.
    turn: Option<i64>,
    marks: Stale,
    /// Goes up with each change, also while nothing is relied on.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    changes: u64,
}
impl Dirty {
    /// Another range of ticks, of so many.
    pub fn note(&mut self, node: Id, start: u64, end: u64, ticks: u64) {
        self.changes += 1;
        if self.turn.is_some() {
            self.marks.insert(node, start, end, ticks);
        }
    }
    /// Every occurrence at every tick.
    pub fn everything(&mut self) {
        self.changes += 1;
        self.turn = None;
        self.marks = Stale::default();
    }
    #[cfg(feature = "sqlite")]
    pub fn changes(&self) -> u64 {
        self.changes
    }
    /// The save of this number took all that had changed by then. If something
    /// changed since, nobody knows what, and nothing is relied on.
    #[cfg(feature = "sqlite")]
    pub fn saved(&mut self, turn: i64, changes: u64) {
        self.turn = (self.changes == changes).then_some(turn);
        self.marks = Stale::default();
    }
    /// Ranges of ticks, if the save of this number was the last one.
    #[cfg(feature = "sqlite")]
    pub fn since(&self, turn: i64) -> Option<Vec<(Id, u64, u64)>> {
        (self.turn == Some(turn)).then(|| self.marks.ranges().collect())
    }
}
