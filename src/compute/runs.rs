//! From which tick on something holds, for one occurrence.
use super::timeline::Stored;
use std::collections::BTreeMap;

/// What holds from a tick on until the next run. None means nothing.
type Held = Option<Stored>;

/// More runs than this move into a tree. Few of them take far less space in a
/// list, and most occurrences have one.
const FEW: usize = 16;

/// Runs by their first tick, in ascending order.
#[derive(Clone)]
pub(super) enum Runs {
    Few(Vec<(u64, Held)>),
    Many(BTreeMap<u64, Held>),
}
impl Default for Runs {
    fn default() -> Self {
        Self::Few(vec![])
    }
}
impl Runs {
    /// The run that a tick belongs to.
    pub fn at(&self, tick: u64) -> Option<&Held> {
        match self {
            Self::Few(runs) => {
                let end = runs.partition_point(|(start, _)| *start <= tick);
                runs[..end].last().map(|(_, held)| held)
            }
            Self::Many(runs) => runs.range(..=tick).next_back().map(|(_, held)| held),
        }
    }
    /// The run that starts at a tick.
    pub fn starting(&self, tick: u64) -> Option<&Held> {
        match self {
            Self::Few(runs) => find(runs, tick).ok().map(|i| &runs[i].1),
            Self::Many(runs) => runs.get(&tick),
        }
    }
    /// Start a run, or replace what holds from there on.
    pub fn insert(&mut self, tick: u64, held: Held) {
        match self {
            Self::Few(runs) => match find(runs, tick) {
                Ok(i) => runs[i].1 = held,
                Err(i) if runs.len() < FEW => {
                    if runs.len() == runs.capacity() {
                        // Grow from one. The default would start with four.
                        runs.reserve_exact(runs.len().max(1));
                    }
                    runs.insert(i, (tick, held));
                }
                Err(_) => {
                    let mut runs: BTreeMap<_, _> = std::mem::take(runs).into_iter().collect();
                    runs.insert(tick, held);
                    *self = Self::Many(runs);
                }
            },
            Self::Many(runs) => _ = runs.insert(tick, held),
        }
    }
    /// Let the run before go on instead of the one that starts here.
    pub fn remove(&mut self, tick: u64) -> Option<Held> {
        match self {
            Self::Few(runs) => find(runs, tick).ok().map(|i| runs.remove(i).1),
            Self::Many(runs) => runs.remove(&tick),
        }
    }
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Few(runs) => runs.is_empty(),
            Self::Many(runs) => runs.is_empty(),
        }
    }
    pub fn iter(&self) -> Box<dyn Iterator<Item = &Held> + '_> {
        match self {
            Self::Few(runs) => Box::new(runs.iter().map(|(_, held)| held)),
            Self::Many(runs) => Box::new(runs.values()),
        }
    }
    /// The first tick of each run.
    pub fn starts(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        match self {
            Self::Few(runs) => Box::new(runs.iter().map(|(start, _)| *start)),
            Self::Many(runs) => Box::new(runs.keys().copied()),
        }
    }
    /// Where the first run starts and where it ends, if another one follows.
    pub fn first_ends(&self) -> Option<(u64, u64)> {
        let mut starts = self.starts();
        starts.next().zip(starts.next())
    }
    /// The run that a tick belongs to and all that follow, with their first ticks.
    #[cfg(feature = "sqlite")]
    pub fn from(&self, tick: u64) -> Box<dyn Iterator<Item = (u64, &Held)> + '_> {
        match self {
            Self::Few(runs) => {
                let end = runs.partition_point(|(start, _)| *start <= tick);
                let rest = runs[end.saturating_sub(1)..].iter();
                Box::new(rest.map(|(start, held)| (*start, held)))
            }
            Self::Many(runs) => {
                let first = runs.range(..=tick).next_back();
                let first = first.map_or(0, |(start, _)| *start);
                Box::new(runs.range(first..).map(|(start, held)| (*start, held)))
            }
        }
    }
    pub fn into_map(self) -> BTreeMap<u64, Held> {
        match self {
            Self::Few(runs) => runs.into_iter().collect(),
            Self::Many(runs) => runs,
        }
    }
}
impl From<BTreeMap<u64, Held>> for Runs {
    fn from(runs: BTreeMap<u64, Held>) -> Self {
        match runs.len() {
            0..=FEW => Self::Few(runs.into_iter().collect()),
            _ => Self::Many(runs),
        }
    }
}
fn find(runs: &[(u64, Held)], tick: u64) -> Result<usize, usize> {
    runs.binary_search_by_key(&tick, |(start, _)| *start)
}
