//! Where the saved rows of a session no longer say what it says.
use super::stale::Stale;
use crate::Id;

/// What a save left behind of results, as the session that made it remembers it.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(super) struct Written {
    /// The number of the save among those that wrote results.
    pub turn: i64,
    /// How much had changed in the session by then.
    pub changes: u64,
    /// What it wrote into the column of that name. If there is another number
    /// now, rows were dropped since.
    pub gaps: i64,
    /// Whether something that holds may have no row.
    pub is_short: bool,
    /// Whether something lost has none. See [`super::state::State::has_gap`].
    pub has_gap: bool,
    /// Whether the file has a list of what a call pays for, in order. See
    /// [`super::log::tables::list`].
    pub is_listed: bool,
    /// Whether every row of the session was written anew, whatever had changed in it.
    pub is_anew: bool,
}

/// Ticks of each occurrence at which something changed since the last save. A
/// change that was taken back stays in here, which costs time and no more.
#[derive(Default)]
pub(super) struct Dirty {
    /// The save that this counts from. None means that no row can be relied on.
    last: Option<Written>,
    marks: Stale,
    /// Goes up with each change, also while nothing is relied on.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    changes: u64,
}
impl Dirty {
    /// Another range of ticks, of so many.
    pub fn note(&mut self, node: Id, start: u64, end: u64, ticks: u64) {
        self.changes += 1;
        if self.last.is_some() {
            self.marks.insert(node, start, end, ticks);
        }
    }
    /// Every occurrence at every tick.
    pub fn everything(&mut self) {
        self.changes += 1;
        self.last = None;
        self.marks = Stale::default();
    }
    #[cfg(feature = "sqlite")]
    pub fn changes(&self) -> u64 {
        self.changes
    }
    /// The save of this number took all that had changed by then. If something
    /// changed since, nobody knows what, and nothing is relied on.
    #[cfg(feature = "sqlite")]
    pub fn saved(&mut self, last: Written) {
        self.last = (self.changes == last.changes).then_some(last);
        self.marks = Stale::default();
    }
    /// The last save, if it was the one of this number.
    #[cfg(feature = "sqlite")]
    pub fn last(&self, turn: i64) -> Option<Written> {
        self.last.filter(|last| last.turn == turn)
    }
    /// Ranges of ticks, if the save of this number was the last one.
    #[cfg(feature = "sqlite")]
    pub fn since(&self, turn: i64) -> Option<Vec<(Id, u64, u64)>> {
        self.last(turn).and_then(|_| self.ranges())
    }
    /// Ranges of ticks since the last save, if it can be relied on.
    #[cfg(feature = "sqlite")]
    pub fn ranges(&self) -> Option<Vec<(Id, u64, u64)>> {
        self.last.map(|_| self.marks.ranges().collect())
    }
}
