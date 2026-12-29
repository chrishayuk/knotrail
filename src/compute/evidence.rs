//! Everything that came from outside the graph.
use super::{grow::make_room, Place};
use crate::{Error, Id, Pin};
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    fmt,
    ops::Deref,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// What was observed at one tick, by ascending ID, in one piece.
pub(super) struct Tick<V> {
    ids: Box<[Id]>,
    values: Box<[V]>,
}
impl<V> Tick<V> {
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (Id, &V)> {
        self.ids.iter().copied().zip(&self.values)
    }
}
impl<V> FromIterator<(Id, V)> for Tick<V> {
    /// The last value counts if there are several for one occurrence.
    fn from_iter<I: IntoIterator<Item = (Id, V)>>(values: I) -> Self {
        let sorted: BTreeMap<Id, V> = values.into_iter().collect();
        let (ids, values): (Vec<Id>, Vec<V>) = sorted.into_iter().unzip();
        Self {
            ids: ids.into(),
            values: values.into(),
        }
    }
}
/// One value of a tick. It stays readable whatever becomes of the evidence.
pub(super) struct Supplied<V> {
    from: Arc<Tick<V>>,
    at: usize,
}
impl<V> Deref for Supplied<V> {
    type Target = V;
    fn deref(&self) -> &V {
        &self.from.values[self.at]
    }
}

/// Where the log of a session is read again.
pub(super) trait Reread<V>: Send + Sync {
    /// What this entry observed at a tick, compared with its digest, and how many bytes
    /// it has.
    fn reread(&self, tick: u64, entry: &Filed) -> Result<(Tick<V>, usize), Error>;
}
/// The entry of a log that holds a tick.
#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(super) struct Filed {
    pub number: u64,
    pub digest: Pin,
}
/// Ticks that a save took, and where they are read again.
#[cfg(feature = "sqlite")]
pub(super) struct Filing<V> {
    pub source: Arc<dyn Reread<V>>,
    /// Each with its entry and the bytes of that.
    pub ticks: Vec<(u64, Filed, usize)>,
}
enum Slot<V> {
    Here(Arc<Tick<V>>),
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    Filed(Filed),
}
/// Ticks that are filed and in memory all the same. The one that nobody asked for the
/// longest goes first.
struct Cache<V> {
    most: usize,
    held: usize,
    turn: u64,
    /// Each with its last turn and its bytes.
    ticks: BTreeMap<u64, (u64, Arc<Tick<V>>, usize)>,
    turns: BTreeMap<u64, u64>,
}
impl<V> Default for Cache<V> {
    fn default() -> Self {
        Self {
            most: 0,
            held: 0,
            turn: 0,
            ticks: BTreeMap::new(),
            turns: BTreeMap::new(),
        }
    }
}
impl<V> Cache<V> {
    fn get(&mut self, tick: u64) -> Option<Arc<Tick<V>>> {
        let (turn, values, _) = self.ticks.get_mut(&tick)?;
        self.turns.remove(turn);
        self.turn += 1;
        *turn = self.turn;
        self.turns.insert(self.turn, tick);
        Some(values.clone())
    }
    fn add(&mut self, tick: u64, values: Arc<Tick<V>>, bytes: usize) {
        // Two workers can have read the same one.
        if bytes > self.most || self.ticks.contains_key(&tick) {
            return;
        }
        self.turn += 1;
        self.turns.insert(self.turn, tick);
        self.ticks.insert(tick, (self.turn, values, bytes));
        self.held += bytes;
        self.trim();
    }
    fn trim(&mut self) {
        while self.held > self.most {
            let Some((_, tick)) = self.turns.pop_first() else {
                return;
            };
            if let Some((_, _, bytes)) = self.ticks.remove(&tick) {
                self.held -= bytes;
            }
        }
    }
}

/// Observations and results supplied in place of running.
///
/// Whoever wants a past tick asks for it and may be refused, because it need not be
/// in memory. That is never the same as nothing having been observed.
pub(super) struct Evidence<V> {
    ticks: Vec<Slot<V>>,
    /// Where to read those that are filed.
    source: Option<Arc<dyn Reread<V>>>,
    cache: Mutex<Cache<V>>,
    /// At how many ticks each occurrence was observed.
    names: BTreeMap<Id, u64>,
    pub replacements: BTreeMap<Place, Arc<V>>,
    /// Observations that are kept but no longer count.
    pub withdrawn: BTreeSet<Place>,
}
/// One observation of an occurrence.
#[non_exhaustive]
pub struct Observed<V> {
    /// When it was observed.
    pub tick: u64,
    /// Whether it still counts, so has not been withdrawn.
    pub counts: bool,
    value: Supplied<V>,
}
impl<V> Observed<V> {
    /// What was observed.
    pub fn value(&self) -> &V {
        &self.value
    }
}
impl<V: fmt::Debug> fmt::Debug for Observed<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Observed")
            .field("tick", &self.tick)
            .field("value", self.value())
            .field("counts", &self.counts)
            .finish()
    }
}
impl<V: PartialEq> PartialEq for Observed<V> {
    fn eq(&self, other: &Self) -> bool {
        (self.tick, self.counts) == (other.tick, other.counts) && self.value() == other.value()
    }
}
impl<V: Eq> Eq for Observed<V> {}
/// A change to what was supplied at one place.
pub(super) enum Correction<V> {
    /// Put this in place of the result, or restore it with None.
    Replace(Option<Arc<V>>),
    /// Whether the observation there stops counting.
    Withdraw(bool),
}
impl<V> Clone for Correction<V> {
    fn clone(&self) -> Self {
        match self {
            Self::Replace(value) => Self::Replace(value.clone()),
            Self::Withdraw(is_withdrawn) => Self::Withdraw(*is_withdrawn),
        }
    }
}
impl<V> Default for Evidence<V> {
    fn default() -> Self {
        Self {
            ticks: vec![],
            source: None,
            cache: Mutex::default(),
            names: BTreeMap::new(),
            replacements: BTreeMap::new(),
            withdrawn: BTreeSet::new(),
        }
    }
}
impl<V> Evidence<V> {
    pub fn ticks(&self) -> u64 {
        self.ticks.len() as u64
    }
    /// Add what was observed at the next tick.
    pub fn push(&mut self, tick: Tick<V>) {
        for id in tick.ids() {
            *self.names.entry(*id).or_default() += 1;
        }
        let length = self.ticks.len() + 1;
        make_room(&mut self.ticks, length);
        self.ticks.push(Slot::Here(Arc::new(tick)));
    }
    /// What was observed at a tick.
    pub fn tick(&self, tick: u64) -> Result<Arc<Tick<V>>, Error> {
        let index = usize::try_from(tick).ok();
        let found = index.and_then(|index| self.ticks.get(index));
        let entry = match found.ok_or(Error::Missing)? {
            Slot::Here(values) => return Ok(values.clone()),
            Slot::Filed(entry) => entry,
        };
        if let Some(values) = self.cache().get(tick) {
            return Ok(values);
        }
        // Read without the lock, so that others can go on.
        let source = self.source.as_ref().ok_or(Error::Unread)?;
        let (values, bytes) = source.reread(tick, entry)?;
        let values = Arc::new(values);
        self.cache().add(tick, values.clone(), bytes);
        Ok(values)
    }
    fn cache(&self) -> MutexGuard<'_, Cache<V>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// These ticks are in a log for good, each in an entry of so many bytes. Keep at most
    /// this many bytes of all that is there, and read the rest again when it is needed.
    #[cfg(feature = "sqlite")]
    pub fn file(&mut self, filing: Filing<V>, most: usize) {
        self.source = Some(filing.source);
        self.cache().most = most;
        // Without a limit all of it stays, with no need to read anything again.
        let is_limited = most < usize::MAX;
        for (tick, entry, bytes) in filing.ticks.into_iter().filter(|_| is_limited) {
            let slot = &mut self.ticks[tick as usize];
            if let Slot::Here(values) = std::mem::replace(slot, Slot::Filed(entry)) {
                self.cache().add(tick, values, bytes);
            }
        }
        self.cache().trim();
    }
    /// Nothing yet, for ticks that are in a log for good. See [`Evidence::file`].
    #[cfg(feature = "sqlite")]
    pub fn from_log(source: Option<Arc<dyn Reread<V>>>, most: usize) -> Self {
        // What nobody could read again has to stay.
        let most = source.as_ref().map_or(usize::MAX, |_| most);
        let evidence = Self {
            source,
            ..Self::default()
        };
        evidence.cache().most = most;
        evidence
    }
    /// Add what an entry of the log observed at the next tick, and give up at once what
    /// there is no room for.
    #[cfg(feature = "sqlite")]
    pub fn push_filed(&mut self, tick: Tick<V>, entry: Filed, bytes: usize) {
        let number = self.ticks();
        self.push(tick);
        if self.cache().most == usize::MAX {
            return;
        }
        if let Some(Slot::Here(values)) = self.ticks.pop() {
            self.ticks.push(Slot::Filed(entry));
            self.cache().add(number, values, bytes);
        }
    }
    /// The same for one that no save has taken yet. Those are always here.
    pub fn unsaved(&self, tick: u64) -> &Tick<V> {
        match &self.ticks[tick as usize] {
            Slot::Here(values) => values,
            Slot::Filed(_) => unreachable!("only what a save took is filed"),
        }
    }
    pub fn observation(&self, place: Place) -> Result<Option<Supplied<V>>, Error> {
        match self.withdrawn.contains(&place) {
            true => Ok(None),
            false => self.recorded(place),
        }
    }
    /// What was observed, even if it no longer counts.
    pub fn recorded(&self, (tick, node): Place) -> Result<Option<Supplied<V>>, Error> {
        // Most occurrences are never observed.
        if !self.names.contains_key(&node) {
            return Ok(None);
        }
        let from = self.tick(tick)?;
        let at = from.ids.binary_search(&node).ok();
        Ok(at.map(|at| Supplied { from, at }))
    }
    /// Every observation of an occurrence, in order of ticks.
    pub fn observed(&self, node: Id) -> impl Iterator<Item = Result<Observed<V>, Error>> + '_ {
        let ticks = match self.names.contains_key(&node) {
            true => 0..self.ticks(),
            false => 0..0,
        };
        ticks.filter_map(move |tick| {
            let found = self.recorded((tick, node)).transpose()?;
            Some(found.map(|value| Observed {
                tick,
                counts: !self.withdrawn.contains(&(tick, node)),
                value,
            }))
        })
    }
    pub fn replacement(&self, place: Place) -> Option<&Arc<V>> {
        self.replacements.get(&place)
    }
    /// Returns the correction that undoes this one.
    pub fn correct(&mut self, place: Place, correction: Correction<V>) -> Correction<V> {
        match correction {
            Correction::Replace(value) => Correction::Replace(match value {
                Some(value) => self.replacements.insert(place, value),
                None => self.replacements.remove(&place),
            }),
            Correction::Withdraw(true) => Correction::Withdraw(!self.withdrawn.insert(place)),
            Correction::Withdraw(false) => Correction::Withdraw(self.withdrawn.remove(&place)),
        }
    }
    /// Forget what was supplied from this tick on, which no save has taken.
    pub fn truncate(&mut self, ticks: u64) {
        for slot in self.ticks.drain((ticks as usize).min(self.ticks.len())..) {
            let Slot::Here(tick) = slot else {
                unreachable!("only what a save took is filed");
            };
            for id in tick.ids() {
                if let Entry::Occupied(mut count) = self.names.entry(*id) {
                    *count.get_mut() -= 1;
                    if *count.get() == 0 {
                        count.remove();
                    }
                }
            }
        }
        self.replacements.split_off(&(ticks, Id::MIN));
        self.withdrawn.split_off(&(ticks, Id::MIN));
    }
    /// Occurrences with a value supplied at a tick.
    pub fn at(&self, tick: u64) -> Result<Vec<Id>, Error> {
        let replaced = self.replacements.range((tick, Id::MIN)..=(tick, Id::MAX));
        let replaced = replaced.map(|((_, id), _)| *id);
        let observed = self.tick(tick)?;
        Ok(observed.ids().iter().copied().chain(replaced).collect())
    }
    /// Occurrences whose result was replaced at a tick.
    pub fn replaced(&self, tick: u64) -> impl Iterator<Item = Id> + '_ {
        let replaced = self.replacements.range((tick, Id::MIN)..=(tick, Id::MAX));
        replaced.map(|((_, id), _)| *id)
    }
    /// Every occurrence that evidence names, and perhaps one several times. This
    /// needs no past tick.
    pub fn occurrences(&self) -> impl Iterator<Item = Id> + '_ {
        let replaced = self.replacements.keys().map(|(_, id)| id);
        self.names.keys().chain(replaced).copied()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const NODES: Id = 5;
    type Plain = Vec<BTreeMap<Id, u32>>;

    /// What was observed, as plain maps say it.
    fn equals(evidence: &Evidence<u32>, plain: &Plain) {
        assert_eq!(evidence.ticks(), plain.len() as u64);
        let mut names = BTreeSet::new();
        for (tick, values) in (0u64..).zip(plain) {
            names.extend(values.keys().copied());
            for id in 0..NODES {
                let found = evidence.recorded((tick, id)).unwrap();
                assert_eq!(found.as_deref(), values.get(&id), "{tick} {id}");
            }
            assert!(evidence.at(tick).unwrap().iter().eq(values.keys()));
        }
        assert!(evidence.occurrences().eq(names));
        for id in 0..NODES {
            let all: Vec<_> = evidence.observed(id).map(Result::unwrap).collect();
            let all = all.iter().map(|o| (o.tick, o.value()));
            let ticks = (0u64..).zip(plain);
            assert!(all.eq(ticks.filter_map(|(tick, values)| Some((tick, values.get(&id)?)))));
        }
    }
    #[test]
    fn it_equals_one_map_for_each_tick() {
        let (mut evidence, mut plain) = (Evidence::default(), Plain::new());
        let mut x = 1u64;
        for step in 0..3_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            match (x >> 60) % 4 {
                0 => {
                    let ticks = (x >> 40) % (plain.len() as u64 + 2);
                    evidence.truncate(ticks);
                    plain.truncate(ticks as usize);
                }
                _ if plain.len() < 12 => {
                    // Not in order, and one of them twice.
                    let some = (0..6).map(|i| ((x >> (30 + 3 * i)) % (2 * NODES), step + i as u32));
                    let some: Vec<_> = some.filter(|(id, _)| *id < NODES).collect();
                    evidence.push(some.iter().copied().collect());
                    plain.push(some.into_iter().collect());
                }
                _ => {}
            }
            equals(&evidence, &plain);
        }
    }
    #[test]
    fn a_tick_that_is_not_there_is_no_empty_one() {
        let mut evidence = Evidence::default();
        evidence.push(Tick::from_iter([(1, 7u32)]));
        assert!(matches!(evidence.recorded((1, 1)), Err(Error::Missing)));
        assert!(matches!(evidence.tick(1), Err(Error::Missing)));
        assert!(evidence.at(1).is_err());
        // Nobody ever observed this one, which needs no tick to say.
        assert!(matches!(evidence.recorded((1, 2)), Ok(None)));
    }
    /// Reads every tick as its number, from entries of so many bytes, and counts.
    #[cfg(feature = "sqlite")]
    struct Counted {
        bytes: usize,
        reads: std::sync::atomic::AtomicUsize,
    }
    #[cfg(feature = "sqlite")]
    impl Reread<u64> for Counted {
        fn reread(&self, tick: u64, _: &Filed) -> Result<(Tick<u64>, usize), Error> {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok((Tick::from_iter([(1, tick)]), self.bytes))
        }
    }
    /// However much is read again, no more of it stays than the limit says. What was asked
    /// for last is still there.
    #[test]
    #[cfg(feature = "sqlite")]
    fn what_is_read_again_stays_within_its_limit() {
        const TICKS: u64 = 12;
        const BYTES: usize = 30;
        for (most, stay) in [(0, 0), (BYTES - 1, 0), (BYTES, 1), (4 * BYTES - 1, 3)] {
            let source = Arc::new(Counted {
                bytes: BYTES,
                reads: 0.into(),
            });
            let reads = || source.reads.load(std::sync::atomic::Ordering::Relaxed);
            let mut evidence = Evidence::default();
            (0..TICKS).for_each(|tick| evidence.push(Tick::from_iter([(1, tick)])));
            let ticks = (0..TICKS).map(|number| {
                let digest = [0; 32];
                (number, Filed { number, digest }, BYTES)
            });
            let filing = Filing {
                source: source.clone(),
                ticks: ticks.collect(),
            };
            evidence.file(filing, most);
            let is_within = || {
                let cache = evidence.cache();
                assert!(cache.held <= most, "{} of {most}", cache.held);
                assert_eq!((cache.ticks.len(), cache.turns.len()), (stay, stay));
            };
            is_within();
            for tick in (0..TICKS).chain((0..TICKS).rev()) {
                assert_eq!(*evidence.recorded((tick, 1)).unwrap().unwrap(), tick);
                is_within();
                let before = reads();
                assert_eq!(*evidence.recorded((tick, 1)).unwrap().unwrap(), tick);
                assert_eq!(reads() == before, stay > 0, "{tick} {most}");
            }
        }
    }
    #[test]
    fn a_value_outlives_the_evidence() {
        let mut evidence = Evidence::default();
        evidence.push(Tick::from_iter([(1, 7u32)]));
        let value = evidence.recorded((0, 1)).unwrap().unwrap();
        evidence.truncate(0);
        assert_eq!((*value, evidence.occurrences().count()), (7, 0));
    }
}
