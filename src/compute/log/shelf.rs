//! Values of checkpoints that are not in memory.
//!
//! A value that a session took over from a checkpoint need not have a row, and need not
//! be among the saved results. So once it is let go, no cause finds it, and only the
//! checkpoint still has it. To compute it from the beginning can take the whole past,
//! and is impossible once its method is gone.
use super::{checkpoint::Checkpoint, standing::Standings, Stored, StoredAs};
use crate::{
    compute::{
        timeline::{Held, Identity, Kept, Placed},
        Codec, Place,
    },
    Error, Pin,
};
use std::{
    ops::Range,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// A checkpoint that was whole, and where it is read again.
struct Shelved {
    /// The entry that names it. Its row has the same number.
    entry: u64,
    digest: Pin,
    /// From the first tick that it has a result of to its end.
    ticks: Range<u64>,
}
/// The checkpoints of a session whose values can be read again. Of each one this keeps
/// a few numbers, and the content of the last one that somebody asked for.
#[derive(Default)]
pub(in crate::compute) struct Shelf {
    /// The oldest first.
    all: Vec<Shelved>,
    open: Mutex<Option<(u64, Arc<Checkpoint>)>>,
}
/// Where checkpoints are read again. **All of one lookup is one transaction.**
pub(in crate::compute) trait Reading {
    /// Whether the repository knows of the same refutations as the session. A receipt of
    /// any session can refute what every session shares.
    fn is_sound(&self) -> Result<bool, Error>;
    /// The bytes of a checkpoint by its entry, or None if they are gone.
    fn checkpoint(&self, entry: u64) -> Result<Option<Vec<u8>>, Error>;
}
/// Where a value is looked for, and which checkpoints may say it.
pub(in crate::compute) struct Wanted<'w> {
    pub place: Place,
    /// Which checkpoints count **now**. One that was refuted since has the right causes
    /// and wrong values.
    pub standings: &'w Standings,
    /// The first tick that the call that asks has changed so far, if it changes any. The
    /// standings hear of that only once the call is accepted. **A checkpoint that reaches
    /// beyond it has the old values.**
    pub changed: Option<u64>,
    /// Only checkpoints of this entry or a later one count.
    pub from: u64,
}
impl Shelf {
    /// Remember a checkpoint that was read and found whole. Later entries come later.
    ///
    /// At opening this is only for what [`Log::start`](super::Log::start) names, which
    /// leaves out what is behind the last one that a session can go on from. One of the
    /// running session comes here after the save, since before that nobody can read it.
    pub fn add(&mut self, entry: u64, checkpoint: &Checkpoint) {
        debug_assert!(self.all.last().is_none_or(|last| last.entry < entry));
        let first = checkpoint.content.results.first_key_value();
        self.all.extend(first.map(|((tick, _), _)| Shelved {
            entry,
            digest: checkpoint.digest(),
            ticks: *tick..checkpoint.content.ticks,
        }));
    }
    /// Say nothing any more, because a result was found to be wrong.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// What a checkpoint says of a place, with its cause. None if none that counts has a
    /// result there, or if the repository knows of another refutation than the session.
    /// That is asked each time, also for what is in memory.
    ///
    /// **A session that is in doubt or learns again asks nothing here,** and at opening
    /// nothing is added for one. Its graphs can differ before any checkpoint is void, so
    /// neither the standings nor `changed` would notice.
    ///
    /// **Ask this only for a place that is lost,** and before its inputs are asked for. To
    /// find out its cause can take the whole past, which this is there to avoid. No cause
    /// has to be compared: whatever changes a tick makes every checkpoint behind it void,
    /// so one that counts has what holds there. A place that is in doubt has a price that
    /// the call pays, and is not to be asked for here.
    ///
    /// **One that was whole and cannot be read any more is an error,** and this never says
    /// that there is no result. [`Error::Damaged`] means that it is gone or another one.
    /// Then the caller computes the result again where the evidence allows that.
    /// [`Error::Unread`] means that it cannot be read now. Then the caller refuses, and
    /// can be asked again.
    pub fn find<C: Codec>(
        &self,
        wanted: &Wanted<'_>,
        codec: &C,
        identity: impl Fn(&C::Value) -> Pin,
        reading: &impl Reading,
    ) -> Result<Option<Placed<C::Value>>, Error> {
        if self.all.is_empty() || !reading.is_sound()? {
            return Ok(None);
        }
        let Wanted {
            place,
            standings,
            changed,
            from,
        } = *wanted;
        let is_void = |s: &Shelved| changed.is_some_and(|tick| tick < s.ticks.end);
        let near = self.all.iter().rev();
        let near = near.filter(|s| s.entry >= from && s.ticks.contains(&place.0));
        for shelved in near.filter(|s| !is_void(s) && standings.vouches_for(s.entry)) {
            let checkpoint = self.checkpoint(shelved, reading)?;
            if let Some(stored) = checkpoint.content.results.get(&place) {
                let placed = stored.placed(codec, identity);
                return placed.map(Some).ok_or(Error::Damaged);
            }
        }
        Ok(None)
    }
    fn checkpoint(
        &self,
        shelved: &Shelved,
        reading: &impl Reading,
    ) -> Result<Arc<Checkpoint>, Error> {
        let open = self.open().clone();
        if let Some((_, checkpoint)) = open.filter(|(entry, _)| *entry == shelved.entry) {
            return Ok(checkpoint);
        }
        // Read without the lock, so that others can go on.
        let bytes = reading.checkpoint(shelved.entry)?.ok_or(Error::Damaged)?;
        let checkpoint = Checkpoint::read(bytes, shelved.digest).map_err(|_| Error::Damaged)?;
        let checkpoint = Arc::new(checkpoint);
        *self.open() = Some((shelved.entry, checkpoint.clone()));
        Ok(checkpoint)
    }
    fn open(&self) -> MutexGuard<'_, Option<(u64, Arc<Checkpoint>)>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
impl Stored {
    /// The result itself. None if the codec cannot read it, or reads another value than
    /// it was.
    pub fn placed<C: Codec>(
        &self,
        codec: &C,
        identity: impl Fn(&C::Value) -> Pin,
    ) -> Option<Placed<C::Value>> {
        let held = match &self.held {
            StoredAs::Pending(waits) => Held::Pending(waits.clone().into()),
            StoredAs::Value {
                identity: is,
                value,
            } => {
                let value = codec.decode(value).filter(|value| identity(value) == *is)?;
                Held::Value {
                    identity: Identity::known(*is),
                    value: Arc::new(value),
                }
            }
        };
        Some(Placed {
            kept: Kept {
                cause: self.cause,
                held,
                seen: None,
            },
            provenance: self.provenance,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{super::checkpoint::Content, *};
    use crate::compute::ExecutionContract;
    use std::{cell::Cell, collections::BTreeMap};

    const NODE: u64 = 7;
    struct Byte;
    impl Codec for Byte {
        type Value = u8;
        fn version(&self) -> Pin {
            [2; 32]
        }
        fn encode(&self, value: &u8) -> Vec<u8> {
            vec![*value]
        }
        fn decode(&self, bytes: &[u8]) -> Option<u8> {
            bytes.first().copied()
        }
    }
    fn identity(value: &u8) -> Pin {
        [*value; 32]
    }
    /// Results at the last two of these ticks. Cause and value are the tick and `more`.
    fn checkpoint(ticks: u64, more: u8) -> Checkpoint {
        let of = |tick: u64| {
            let value = tick as u8 + more;
            let stored = Stored {
                cause: [tick as u8; 32],
                provenance: [9; 32],
                held: StoredAs::Value {
                    identity: identity(&value),
                    value: vec![value],
                },
            };
            ((tick, NODE), stored)
        };
        let content = Content {
            contract: ExecutionContract {
                operations: [1; 32],
                codec: [2; 32],
                numerics: None,
            },
            methods: None,
            ticks,
            commits: vec![(0, [3; 32])],
            results: BTreeMap::from([of(ticks - 2), of(ticks - 1)]),
        };
        Checkpoint::new((ticks, [4; 32]), None, content)
    }
    /// Checkpoints of 10, 20 and 21 ticks, by the same number of their entries. All count.
    struct World {
        shelf: Shelf,
        rows: BTreeMap<u64, Vec<u8>>,
        standings: Standings,
        reads: Cell<usize>,
        is_sound: Result<bool, Error>,
        is_busy: bool,
    }
    impl Reading for World {
        fn is_sound(&self) -> Result<bool, Error> {
            self.is_sound
        }
        fn checkpoint(&self, entry: u64) -> Result<Option<Vec<u8>>, Error> {
            self.reads.set(self.reads.get() + 1);
            match self.is_busy {
                true => Err(Error::Unread),
                false => Ok(self.rows.get(&entry).cloned()),
            }
        }
    }
    impl World {
        fn new() -> Self {
            let mut world = Self {
                shelf: Shelf::default(),
                rows: BTreeMap::new(),
                standings: Standings::default(),
                reads: Cell::new(0),
                is_sound: Ok(true),
                is_busy: false,
            };
            for ticks in [10, 20, 21] {
                let made = checkpoint(ticks, 0);
                world.shelf.add(ticks, &made);
                world.rows.insert(ticks, made.as_bytes().to_vec());
                world.standings.add(ticks, made.digest(), ticks);
                world.standings.held.insert(ticks, None);
            }
            let all = world.standings.all.iter_mut();
            all.for_each(|standing| standing.is_confirmed = true);
            world
        }
        fn find_from(
            &self,
            from: u64,
            changed: Option<u64>,
            tick: u64,
        ) -> Result<Option<u8>, Error> {
            let wanted = Wanted {
                place: (tick, NODE),
                standings: &self.standings,
                changed,
                from,
            };
            let found = self.shelf.find(&wanted, &Byte, identity, self)?;
            Ok(found.map(|placed| {
                assert_eq!(
                    (placed.kept.cause, placed.provenance),
                    ([tick as u8; 32], [9; 32])
                );
                *placed.kept.value().unwrap()
            }))
        }
        fn find(&self, tick: u64) -> Result<Option<u8>, Error> {
            self.find_from(0, None, tick)
        }
    }
    #[test]
    fn a_value_is_found_where_a_checkpoint_has_it_and_nowhere_else() {
        let world = World::new();
        for tick in 0..30 {
            let right = [8, 9, 18, 19, 20].contains(&tick);
            assert_eq!(world.find(tick), Ok(right.then_some(tick as u8)), "{tick}");
        }
        assert_eq!(world.find_from(20, None, 9), Ok(None));
    }
    /// The call that asks has corrected something and is not accepted yet, so the
    /// standings do not know of it.
    #[test]
    fn a_change_that_is_being_made_silences_what_reaches_beyond_it() {
        let world = World::new();
        // One that is in memory too.
        assert_eq!(world.find(9), Ok(Some(9)));
        for changed in 0..25 {
            let found = |tick| world.find_from(0, Some(changed), tick);
            // The end of the first checkpoint that has the tick, as 19 is in two.
            for (tick, end) in [(8, 10), (9, 10), (18, 20), (19, 20), (20, 21)] {
                let right = (changed >= end).then_some(tick as u8);
                assert_eq!(found(tick), Ok(right), "{tick} after a change at {changed}");
            }
        }
    }
    #[test]
    fn one_checkpoint_is_read_once_for_all_that_it_has() {
        let world = World::new();
        assert_eq!((world.find(8), world.find(9)), (Ok(Some(8)), Ok(Some(9))));
        assert_eq!(world.find(5), Ok(None));
        assert_eq!(world.reads.get(), 1);
        _ = world.find(20);
        _ = world.find(9);
        assert_eq!(world.reads.get(), 3);
    }
    /// Its causes are right, so only the standings tell that its values are not. That
    /// holds for one that is in memory already as well.
    #[test]
    fn one_that_does_not_count_any_more_says_nothing() {
        let changes: [fn(&mut Standings); 4] = [
            |s| s.all[0].is_refuted = true,
            |s| s.all[0].is_void = true,
            |s| s.all[0].is_confirmed = false,
            |s| _ = s.held.remove(&10),
        ];
        for change in changes {
            let mut world = World::new();
            assert_eq!(world.find(9), Ok(Some(9)));
            change(&mut world.standings);
            assert_eq!(world.find(9), Ok(None));
            // Tick 19 is in two of them.
            world.standings.all[2].is_refuted = true;
            assert_eq!(world.find(19), Ok(Some(19)));
        }
    }
    #[test]
    fn one_that_cannot_be_read_any_more_is_refused() {
        let mut world = World::new();
        let whole = world.rows.remove(&10);
        assert_eq!(world.find(9), Err(Error::Damaged));
        let mut broken = whole.clone().unwrap();
        *broken.last_mut().unwrap() ^= 1;
        // The first one is whole by itself, and has other values under the same causes.
        for bytes in [checkpoint(10, 1).as_bytes().to_vec(), broken, vec![]] {
            world.rows.insert(10, bytes);
            assert_eq!(world.find(9), Err(Error::Damaged));
        }
        // What others have is still there, and this one too once it is back.
        assert_eq!(world.find(18), Ok(Some(18)));
        world.rows.extend(whole.map(|bytes| (10, bytes)));
        assert_eq!(world.find(9), Ok(Some(9)));
        world.is_busy = true;
        // This one is still in memory, and the other is not.
        assert_eq!(world.find(9), Ok(Some(9)));
        assert_eq!(world.find(18), Err(Error::Unread));
        world.is_busy = false;
        assert_eq!(world.find(18), Ok(Some(18)));
    }
    #[test]
    fn a_value_that_the_codec_reads_otherwise_is_refused() {
        let world = World::new();
        let wanted = Wanted {
            place: (18, NODE),
            standings: &world.standings,
            changed: None,
            from: 0,
        };
        let found = world.shelf.find(&wanted, &Byte, |_| [0; 32], &world);
        assert!(matches!(found, Err(Error::Damaged)));
    }
    /// Another session of the repository found a difference meanwhile. What is in memory
    /// says nothing then either.
    #[test]
    fn nothing_is_said_once_the_repository_knows_of_another_refutation() {
        let mut world = World::new();
        assert_eq!(world.find(9), Ok(Some(9)));
        world.is_sound = Ok(false);
        assert_eq!((world.find(9), world.find(18)), (Ok(None), Ok(None)));
        // Not to know is not the same as to know of none.
        world.is_sound = Err(Error::Unread);
        assert_eq!(world.find(9), Err(Error::Unread));
        world.is_sound = Ok(true);
        assert_eq!(world.find(9), Ok(Some(9)));
        world.shelf.clear();
        assert_eq!(world.find(9), Ok(None));
    }
}
