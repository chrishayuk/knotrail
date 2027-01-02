//! Which commit each tick runs on.
use super::{
    grow::make_room,
    index::{Base, Reader},
    rows::{Known, Rows},
};
use crate::{
    ordered2::{Graph, Lookups, Store},
    Error, Id, Pin,
};
use std::ops::Deref;

/// One commit per tick, and last the one for the tick still to come.
#[derive(Clone)]
pub(super) struct Revisions {
    /// The last one holds for all ticks from there on.
    pins: Vec<Pin>,
    ticks: u64,
}
impl Revisions {
    /// The same commit at every tick.
    pub fn fixed(pin: Pin, ticks: u64) -> Self {
        Self {
            pins: vec![pin],
            ticks,
        }
    }
    /// Whether every tick runs on one commit, the next one too.
    pub fn is_fixed(&self) -> bool {
        self.pins.len() == 1
    }
    /// The commit that the next tick will run on.
    pub fn tip(&self) -> Pin {
        *self.pins.last().expect("never empty")
    }
    pub fn at(&self, tick: u64) -> Option<Pin> {
        let pin = self.pins.get(usize::try_from(tick).ok()?).copied();
        (tick <= self.ticks).then(|| pin.unwrap_or(self.tip()))
    }
    /// The commit at a tick, and at every later one with another commit than the
    /// tick before it.
    pub fn runs(&self, start: u64) -> Vec<(u64, Pin)> {
        let mut runs: Vec<(u64, Pin)> = vec![];
        // Every tick behind the last pin runs on that.
        for tick in start..=self.ticks.min(start.max(self.pins.len() as u64)) {
            let pin = self.at(tick).unwrap_or(self.tip());
            if runs.last().is_none_or(|(_, last)| *last != pin) {
                runs.push((tick, pin));
            }
        }
        runs
    }
    pub fn set(&mut self, tick: u64, pin: Pin) {
        // Whatever comes behind it stays as it is.
        let spelled = (tick + 1).min(self.ticks) as usize + 1;
        if self.pins.len() < spelled {
            make_room(&mut self.pins, spelled);
            self.pins.resize(spelled, self.tip());
        }
        self.pins[tick as usize] = pin;
    }
    /// Let this tick and all after it run on one commit.
    pub fn set_from(&mut self, tick: u64, pin: Pin) {
        let length = tick as usize;
        make_room(&mut self.pins, length + 1);
        self.pins.resize(length, self.tip());
        self.pins.push(pin);
    }
    /// Let the tick after the next one start from the same commit.
    pub fn extend(&mut self) {
        self.ticks += 1;
    }
    /// Keep this many ticks and the one after them.
    pub fn truncate(&mut self, ticks: u64) {
        self.pins.truncate(ticks as usize + 1);
        self.ticks = ticks;
    }
}
/// The graph at each tick. One graph is already open, usually the only one.
pub(super) struct Graphs<'r, 'g> {
    open: Opened<'r, 'g>,
    pub revisions: &'r Revisions,
    /// What is known of one commit without looking.
    rows: &'r Rows,
    /// Where all other graphs are read, if not where this one is.
    others: Option<&'g Store<'g>>,
    /// What the session has not asked the consumer about.
    pub index: Option<Reader<'r, 'g>>,
}
impl<'r, 'g> Graphs<'r, 'g> {
    pub fn new(
        open: Opened<'r, 'g>,
        revisions: &'r Revisions,
        rows: &'r Rows,
        base: Option<&'r Base>,
    ) -> Self {
        Self {
            index: base.map(|base| Reader::new(base, *open.graph())),
            open,
            others: None,
            revisions,
            rows,
        }
    }
    /// Read all graphs but the open one there. See [`Store::aside`].
    pub fn beside(self, others: Option<&'g Store<'g>>) -> Self {
        Self { others, ..self }
    }
    /// An occurrence at a tick, if it was kept.
    pub fn kept(&self, tick: u64, id: Id) -> Option<&'r Known> {
        self.rows.get(self.revisions.at(tick)?, id)
    }
    pub fn at(&self, tick: u64) -> Result<Opened<'_, 'g>, Error> {
        self.open(self.revisions.at(tick).ok_or(Error::Missing)?)
    }
    pub fn open(&self, pin: Pin) -> Result<Opened<'_, 'g>, Error> {
        let open = self.open.graph();
        let store = self.others.unwrap_or(open.store());
        Ok(match pin == open.commit() {
            true => Opened::Shared(&self.open),
            false => Opened::own(Graph::named(store, pin)?),
        })
    }
    /// The one that is open already.
    pub fn shared(&self) -> &Lookups<'g> {
        &self.open
    }
}
/// A graph to read from, shared with other readers if it is the open one.
pub(super) enum Opened<'r, 'g> {
    Shared(&'r Lookups<'g>),
    Own(Box<Lookups<'g>>),
}
impl<'g> Opened<'_, 'g> {
    /// A graph for this reader alone.
    pub fn own(graph: Graph<'g>) -> Self {
        Self::Own(Box::new(Lookups::new(graph)))
    }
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
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_equals_one_commit_for_each_tick() {
        let (mut short, mut plain) = (Revisions::fixed([0; 32], 5), vec![0u8; 6]);
        let mut x = 1u64;
        for _ in 0..20_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tick, pin) = ((x >> 40) as usize % plain.len(), (x >> 50) as u8);
            match (x >> 60) % 6 {
                0 => {
                    short.set_from(tick as u64, [pin; 32]);
                    plain[tick..].fill(pin);
                }
                1 | 2 if plain.len() < 40 => {
                    short.extend();
                    plain.push(plain[plain.len() - 1]);
                }
                3 => {
                    short.truncate(tick as u64);
                    plain.truncate(tick + 1);
                }
                _ => {
                    short.set(tick as u64, [pin; 32]);
                    plain[tick] = pin;
                }
            }
            let at = |tick: usize| short.at(tick as u64).map(|pin| pin[0]);
            assert!((0..plain.len()).all(|tick| at(tick) == Some(plain[tick])));
            assert_eq!(
                (at(plain.len()), short.tip()[0]),
                (None, plain[plain.len() - 1])
            );
        }
    }
}
