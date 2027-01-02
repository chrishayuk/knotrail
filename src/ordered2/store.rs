//! Object lookup across immutable segments, and staging of new objects.
#[cfg(feature = "dense")]
use super::dense::changed::{changes, Change};
use super::{
    failure::Failure,
    outside::Outside,
    schema::{Derived, Map},
    segment::{self, Entry, Mounted, Segment, Verify},
};
use crate::{pin, Error, Pin};
use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    fmt,
    hash::{BuildHasherDefault, Hasher},
    io::Write,
};

/// Read access to objects by digest.
pub(crate) trait Objects {
    /// None only if every place was read that could have it.
    fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error>;
    /// One that something else names. If it is not there, then a part of that is lost,
    /// which is another answer than that nothing was there.
    fn get(&self, id: &Pin) -> Result<&[u8], Error> {
        self.find(id)?.ok_or(Error::Incomplete)
    }
}
/// Accepts new objects and names them.
pub(crate) trait Sink {
    fn put(&mut self, bytes: Vec<u8>) -> Pin;
    /// Whether it could not keep something. Then going on is for nothing.
    fn has_failed(&self) -> bool {
        false
    }
}
/// Names objects without keeping them.
pub(crate) struct Digests;
impl Sink for Digests {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        pin(&bytes)
    }
}
/// Digests are already uniform, so their first word is a sufficient hash.
#[derive(Default)]
pub(crate) struct Prefix(u64);
impl Hasher for Prefix {
    fn write(&mut self, bytes: &[u8]) {
        if let Some(word) = bytes.first_chunk() {
            self.0 = u64::from_le_bytes(*word);
        }
    }
    // Arrays hash their constant length first. It carries no information.
    fn write_usize(&mut self, _: usize) {}
    fn finish(&self) -> u64 {
        self.0
    }
}
pub(crate) type ByPin<T> = HashMap<Pin, T, BuildHasherDefault<Prefix>>;

struct Attached<'b> {
    pin: Pin,
    bytes: Cow<'b, [u8]>,
    verify: Verify,
}
impl Attached<'_> {
    /// Bytes that this store has to itself.
    fn own(&self) -> usize {
        match &self.bytes {
            Cow::Owned(bytes) => bytes.len(),
            Cow::Borrowed(_) => 0,
        }
    }
}
/// How many segments that its repository lacks a store passes over at a time, when it
/// looks for some to give up.
const PASSED: usize = 8;

/// Immutable segments and a rebuilt directory. Segments can borrow a mapping
/// owned by the caller. The backing bytes must not change while borrowed.
#[derive(Default)]
pub struct Store<'b> {
    /// None where one was given up.
    segments: Vec<Option<Attached<'b>>>,
    /// Places in that list which are free.
    free: Vec<usize>,
    /// Segments with bytes of their own, and how many bytes. The next one to give up
    /// comes first.
    own: VecDeque<usize>,
    own_bytes: usize,
    /// See [`Store::hold_at_most`]. None without a limit.
    most: Option<usize>,
    index: ByPin<(usize, Entry)>,
    mounted: Vec<Mounted<'b>>,
    /// What a repository holds besides, read when it is asked for.
    outside: Option<Outside>,
    /// See [`Store::aside`].
    behind: Option<&'b Store<'b>>,
    /// Indexes that its repository leaves out.
    lacks: Vec<Derived>,
    /// See [`Store::keep_changes`].
    #[cfg(feature = "dense")]
    has_changes: bool,
}
impl fmt::Debug for Store<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (objects, bytes) = self.size();
        f.debug_struct("Store")
            .field("objects", &objects)
            .field("bytes", &bytes)
            .finish_non_exhaustive()
    }
}
/// The part of a limit that directories can take.
fn for_directories(most: usize) -> usize {
    most / 8
}
/// The part that objects can take which were read from the repository. With the directories
/// it is one half.
fn for_reading(most: usize) -> usize {
    most / 2 - for_directories(most)
}
impl<'b> Store<'b> {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
    /// Admit a segment under an independently retained pin.
    pub fn attach(
        &mut self,
        bytes: impl Into<Cow<'b, [u8]>>,
        expected: Pin,
        verify: Verify,
    ) -> Result<(), Error> {
        let bytes = bytes.into();
        let entries = segment::open(&bytes, expected, verify)?;
        let segment = Attached {
            pin: expected,
            bytes,
            verify,
        };
        self.insert(segment, entries);
        Ok(())
    }
    /// Read a large segment in place, for example through a memory mapping.
    ///
    /// Only the header is read here, so the cost does not depend on size.
    /// Each object is hashed when first used. The bytes must not change
    /// afterwards. Damage surfaces as a refused read, not at this call. No pin is given,
    /// so if the directory is damaged, an object that is there can be reported as missing.
    pub fn mount(&mut self, bytes: impl AsRef<[u8]> + Send + Sync + 'b) -> Result<(), Error> {
        self.mounted.push(Mounted::open(Box::new(bytes), None)?);
        Ok(())
    }
    /// The same for one whose pin is known. Its directory is compared with that before
    /// anything counts as absent.
    #[cfg(feature = "sqlite")]
    pub(crate) fn mount_as(
        &mut self,
        bytes: impl AsRef<[u8]> + Send + Sync + 'b,
        pin: Pin,
    ) -> Result<(), Error> {
        self.mounted
            .push(Mounted::open(Box::new(bytes), Some(pin))?);
        Ok(())
    }
    /// Look there for everything that is not here.
    #[cfg(feature = "sqlite")]
    pub(crate) fn read_from(&mut self, outside: Outside) {
        if let Some(most) = self.most {
            outside.hold_directories(Some(for_directories(most)));
        }
        self.outside = Some(outside);
    }
    /// Admit a segment sealed in this process. Its bodies were just hashed.
    pub(crate) fn admit(&mut self, segment: Segment) -> Result<(), Error> {
        let pin = segment.pin();
        let entries = segment::open(segment.bytes(), pin, Verify::OnRead)?;
        let segment = Attached {
            pin,
            bytes: Cow::Owned(segment.into_bytes()),
            verify: Verify::Now,
        };
        self.insert(segment, entries);
        self.trim();
        Ok(())
    }
    fn insert(&mut self, segment: Attached<'b>, entries: Vec<Entry>) {
        let own = segment.own();
        let at = self.free.pop().unwrap_or(self.segments.len());
        match self.segments.get_mut(at) {
            Some(slot) => *slot = Some(segment),
            None => self.segments.push(Some(segment)),
        }
        if own > 0 {
            self.own.push_back(at);
            self.own_bytes += own;
        }
        for e in entries {
            self.index.entry(e.pin).or_insert((at, e));
        }
    }
    /// Keep about so many bytes of the graph in memory, from now on. Whatever goes is
    /// read again from the repository when somebody asks for it, and checked.
    ///
    /// This counts for a store that [`Repository::load`](super::Repository::load) opened
    /// with [`Verify::OnRead`]. Any other store has nothing to read again from and keeps
    /// all. New commits can take one half, and the oldest of them go first. What was read from
    /// the repository can take the other: three eighths of the whole for objects, and one for
    /// the directories that say where they are.
    ///
    /// Of its directory each segment keeps at least 32 windows of 4,032 bytes, also if that is
    /// more than the eighth. In a long history that is a small part of it, and then nearly
    /// every read of an object reads the file again to find it. Without a limit all that was
    /// read of the directories stays.
    ///
    /// A new commit goes only after all of it was read from the repository and found
    /// whole. One that was never published stays, however much that is. If the files are
    /// lost or put back to an older copy later, a read of what went is refused as
    /// [`Error::Incomplete`], and never taken for something that was not there.
    ///
    /// **Save before a [compaction](super::Repository::compact),** also before one by another
    /// process. It can drop the graphs of a correction that is not saved. Then the next call
    /// is refused as [`Error::Incomplete`], and a save cures it.
    ///
    /// The store looks at this when a commit is admitted and when an
    /// [`Evolution`](crate::compute::Evolution) changes something, and each
    /// tick that one learns from. A call that goes far back reads the graphs of earlier ticks
    /// for itself, about a quarter of the limit at a time beside this. What it reads of the
    /// graph that it is given stays until the next change, so that can go beyond the limit.
    /// Setting it again looks at once.
    pub fn hold_at_most(&mut self, bytes: usize) {
        self.most = (bytes < usize::MAX).then_some(bytes);
        if let Some(outside) = &self.outside {
            outside.hold_directories(self.most.map(for_directories));
        }
        self.trim();
    }
    /// About how many bytes of the graph are in memory now, without what is mapped or
    /// borrowed and without the directories, for which a limit has room apart.
    pub fn in_memory(&self) -> usize {
        self.own_bytes + self.outside.as_ref().map_or(0, Outside::known_bytes)
    }
    /// A store that reads the same, and keeps what it has to read for itself. A call that
    /// goes through many commits makes a new one from time to time, as nobody can give up
    /// what a store has read while somebody borrows from it. None if there is no limit.
    #[cfg(feature = "compute")]
    pub(crate) fn aside(&self) -> Option<Store<'_>> {
        let (most, outside) = (self.most?, self.outside.as_ref()?);
        Some(Store {
            most: Some(most),
            outside: Some(outside.anew()),
            behind: Some(self),
            ..Store::new()
        })
    }
    /// Whether such a store has read so much that it is time for a new one.
    #[cfg(feature = "compute")]
    pub(crate) fn is_full(&self) -> bool {
        self.in_memory() > self.most.map_or(usize::MAX, |most| most / 4)
    }
    /// Give up what was read, if that is more than the limit leaves room for. No commit goes.
    #[cfg(feature = "compute")]
    pub(crate) fn forget_read(&mut self) {
        if let (Some(most), Some(outside)) = (self.most, &mut self.outside) {
            outside.forget_beyond(for_reading(most));
        }
    }
    /// Give up what [`Store::hold_at_most`] leaves no room for.
    pub(crate) fn trim(&mut self) {
        let (Some(most), Some(outside)) = (self.most, &mut self.outside) else {
            return;
        };
        let half = most / 2;
        outside.forget_beyond(for_reading(most));
        let mut passed = 0;
        for _ in 0..self.own.len() {
            if self.own_bytes <= half || passed == PASSED {
                break;
            }
            let Some(at) = self.own.pop_front() else {
                break;
            };
            let Some(segment) = &self.segments[at] else {
                continue;
            };
            let entries = segment::open(&segment.bytes, segment.pin, Verify::OnRead);
            let entries = entries.unwrap_or_default();
            // Read all of it, so that good bytes never go for damaged ones.
            let is_there = |e: &Entry| outside.has_whole(&e.pin);
            if entries.is_empty() || !entries.iter().all(is_there) {
                self.own.push_back(at);
                passed += 1;
                continue;
            }
            self.own_bytes -= segment.own();
            self.segments[at] = None;
            self.free.push(at);
            for e in entries {
                if self.index.get(&e.pin).is_some_and(|(is, _)| *is == at) {
                    self.index.remove(&e.pin);
                }
            }
        }
    }
    /// Stored objects and total segment bytes. An object that several segments
    /// hold can count more than once.
    pub fn size(&self) -> (usize, usize) {
        let attached: usize = self.segments.iter().flatten().map(|s| s.bytes.len()).sum();
        let mounted: usize = self.mounted.iter().map(Mounted::size).sum();
        let in_mounted: usize = self.mounted.iter().map(Mounted::len).sum();
        let (outside, more) = self.outside.as_ref().map_or((0, 0), Outside::size);
        let objects = in_mounted + self.index.len() + outside;
        (objects, attached + mounted + more)
    }
    /// The length of an object, or None if it is not found. A damaged directory can hide it.
    pub(crate) fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        if let Some((_, entry)) = self.index.get(id) {
            return Ok(Some(entry.len));
        }
        let mounted = self.mounted.iter().find_map(|m| m.find(id));
        if let Some(behind) = self.behind {
            return behind.length(id);
        }
        match (mounted, &self.outside) {
            (Some((_, entry)), _) => Ok(Some(entry.len)),
            (None, Some(outside)) => outside.length(id),
            (None, None) => Ok(None),
        }
    }
    /// Whether the directories list all of these. False says nothing: then somebody has to
    /// look at each.
    #[cfg(feature = "compute")]
    pub(crate) fn lists(&self, mut ids: Vec<Pin>) -> bool {
        // Neighbours are in the same window of a directory.
        ids.sort_unstable();
        ids.dedup();
        // What it has itself takes no reading. All others are asked for at once.
        ids.retain(|id| {
            let is_mounted = || self.mounted.iter().any(|m| m.find(id).is_some());
            !self.index.contains_key(id) && !is_mounted()
        });
        match (self.behind, &self.outside) {
            _ if ids.is_empty() => true,
            (Some(behind), _) => behind.lists(ids),
            (None, Some(outside)) => matches!(outside.lists(&ids), Ok(true)),
            (None, None) => false,
        }
    }
    /// The same in the dense form, leaves first. Nothing that has to be read from a
    /// repository stays in memory but the table of places. `bases` has for some of the
    /// chunks another one that they differ little from. With `places` the pack has a table
    /// of them, see [`Self::node_keys`].
    #[cfg(feature = "dense")]
    pub(crate) fn pack_dense(
        &self,
        ids: &[Pin],
        bases: &ByPin<Pin>,
        places: &std::sync::Arc<super::dense::Lookup>,
        out: &mut impl Write,
    ) -> Result<Pin, Failure> {
        let mut writer = super::dense::DenseWriter::placed(out, places.clone())?;
        let mut above: Vec<Vec<Pin>> = vec![];
        let mut put = |id: &Pin, level: u8| -> Result<Option<u8>, Failure> {
            let body = self.once(&[*id]).remove(0)?;
            if pin(&body) != *id {
                return Err(Error::Damaged.into());
            }
            let is = super::dense::level(&body);
            if is == level {
                let mut is_written = false;
                if let Some(near) = bases.get(id) {
                    let base = writer.base(near);
                    let old = self.once(&[base]).remove(0)?;
                    is_written = writer.put_change((*id, &body), (near, &base, &old))?;
                }
                if !is_written {
                    writer.put(*id, &body)?;
                }
            }
            Ok((is > level).then_some(is))
        };
        for id in ids {
            if let Some(level) = put(id, 0)? {
                let level = usize::from(level);
                above.resize(above.len().max(level), vec![]);
                above[level - 1].push(*id);
            }
        }
        for (level, ids) in (1..).zip(&above) {
            for id in ids {
                put(id, level)?;
            }
        }
        Ok(writer.finish()?.0)
    }
    /// The keys of every leaf of `N` among these objects, in no order and perhaps more than
    /// once. Each is compared with its digest.
    #[cfg(feature = "dense")]
    pub(crate) fn node_keys(&self, ids: &[Pin]) -> Result<Vec<u64>, Failure> {
        let mut keys = vec![];
        for id in ids {
            let body = self.once(&[*id]).remove(0)?;
            if pin(&body) != *id {
                return Err(Error::Damaged.into());
            }
            keys.extend(super::dense::node_keys(&body).unwrap_or_default());
        }
        Ok(keys)
    }
    /// Write distinct objects as one segment, bodies in the given order, and
    /// return its pin. Each body is rehashed so that damage never spreads.
    pub(crate) fn pack(&self, ids: &[Pin], out: &mut impl Write) -> Result<Pin, Failure> {
        let sizes = ids
            .iter()
            .map(|id| match self.length(id)? {
                Some(len) => Ok((*id, len)),
                // This says why.
                None => Ok((*id, self.get(id)?.len())),
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let (directory, _) = segment::directory(&sizes);
        out.write_all(&directory)?;
        for (id, len) in sizes {
            let body = self.get(&id)?;
            if body.len() != len || pin(body) != id {
                return Err(Error::Damaged.into());
            }
            segment::append(out, body)?;
        }
        Ok(pin(&directory))
    }
}
impl Objects for Store<'_> {
    fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        if let Some(body) = self.here(id)? {
            return Ok(Some(body));
        }
        let found = self.outside.as_ref().map_or(Ok(None), |o| o.find(id))?;
        if found.is_none() {
            let mounted = self.mounted.iter();
            let behind = self.behind.iter().flat_map(|behind| &behind.mounted);
            mounted.chain(behind).try_for_each(Mounted::check)?;
        }
        Ok(found)
    }
}
impl Store<'_> {
    /// Say that its repository can keep a chunk as what differs from an older one.
    #[cfg(feature = "dense")]
    pub(crate) fn keep_changes(&mut self) {
        self.has_changes = true;
    }
    #[cfg(feature = "dense")]
    pub(crate) fn keeps_changes(&self) -> bool {
        self.has_changes || self.behind.is_some_and(Self::keeps_changes)
    }
    /// Say which indexes need not be there.
    #[cfg(feature = "dense")]
    pub(crate) fn leave_out(&mut self, lacks: Vec<Derived>) {
        self.lacks = lacks;
    }
    /// Whether this map can be absent although nothing is wrong.
    pub(crate) fn may_lack(&self, map: Map) -> bool {
        self.lacks.iter().any(|derived| derived.map() == map)
            || self.behind.is_some_and(|behind| behind.may_lack(map))
    }
    /// Tell an index that was left out from an object that is lost.
    pub(crate) fn explain<T>(&self, map: Map, read: Result<T, Error>) -> Result<T, Error> {
        match read {
            Err(Error::Incomplete) if self.may_lack(map) => Err(Error::Unindexed),
            read => read,
        }
    }
    /// The bytes of some objects, each with its own outcome. What has to be read from
    /// outside is not kept.
    pub(crate) fn once(&self, ids: &[Pin]) -> Vec<Result<Cow<'_, [u8]>, Error>> {
        let here: Vec<_> = ids.iter().map(|id| self.here(id)).collect();
        let is_away = |found: &Result<Option<&[u8]>, Error>| *found == Ok(None);
        let away = ids.iter().zip(&here).filter(|(_, found)| is_away(found));
        let away: Vec<Pin> = away.map(|(id, _)| *id).collect();
        let read = self.outside.as_ref().filter(|_| !away.is_empty());
        let mut read = read
            .map(|outside| outside.once(&away))
            .into_iter()
            .flatten();
        let mut out = Vec::with_capacity(ids.len());
        for (id, found) in ids.iter().zip(here) {
            out.push(match found {
                Ok(Some(body)) => Ok(Cow::Borrowed(body)),
                Err(e) => Err(e),
                Ok(None) => match read.next() {
                    Some(Ok(Some(body))) => Ok(Cow::Owned(body)),
                    Some(Err(e)) => Err(e),
                    // This says why.
                    Some(Ok(None)) | None => self.get(id).map(Cow::Borrowed),
                },
            });
        }
        out
    }
    /// An object that need not be read from outside.
    fn here(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        let Some((segment, entry)) = self.index.get(id) else {
            let found = self.mounted.iter().find_map(|m| Some((m, m.find(id)?)));
            if let Some((mounted, (i, entry))) = found {
                return mounted.body(i, &entry).map(Some);
            }
            let known = self.outside.as_ref().and_then(|outside| outside.known(id));
            return match (known, self.behind) {
                (None, Some(behind)) => behind.here(id),
                (known, _) => Ok(known),
            };
        };
        let segment = self.segments[*segment].as_ref().ok_or(Error::Incomplete)?;
        let body = entry.body(&segment.bytes);
        if segment.verify == Verify::OnRead && pin(body) != *id {
            return Err(Error::Damaged);
        }
        Ok(Some(body))
    }
}
/// An object that a commit needs and did not bring, because the store that
/// prepared it had it already.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(crate) struct Shared {
    pub pin: Pin,
    pub bytes: Vec<u8>,
}
/// New objects awaiting one segment. Objects already stored are shared.
pub(crate) struct Stage<'s> {
    store: &'s Store<'s>,
    /// In the order they were made, which keeps related objects together.
    new: Vec<(Pin, Vec<u8>)>,
    positions: ByPin<usize>,
    /// Made again although the store has them. Whoever publishes them has to know
    /// whether they are published already.
    shared: ByPin<Vec<u8>>,
    /// New chunks, each with one that it replaces.
    #[cfg(feature = "dense")]
    bases: ByPin<Pin>,
}
impl<'s> Stage<'s> {
    pub fn new(store: &'s Store<'s>) -> Self {
        Self {
            store,
            new: vec![],
            positions: ByPin::default(),
            shared: ByPin::default(),
            #[cfg(feature = "dense")]
            bases: ByPin::default(),
        }
    }
    /// Note that a new chunk stands where an old one stood. It says nothing of the content.
    #[cfg(feature = "dense")]
    pub fn replaces(&mut self, new: Pin, old: Pin) {
        if new != old {
            self.bases.insert(new, old);
        }
    }
    /// The new chunks as what differs from older ones, for a repository that keeps them so.
    #[cfg(feature = "dense")]
    pub fn changes(&self) -> ByPin<Change> {
        if !self.store.keeps_changes() {
            return ByPin::default();
        }
        let read = |id: &Pin| self.store.get(id).ok();
        changes(&self.new, &self.bases, read)
    }
    /// Take back an object that nothing refers to after all. A segment holds
    /// only what its commit needs, so compaction never drops part of one.
    ///
    /// Only for what lies above the final root of a map. No other part of the
    /// graph can refer to that: chunks name their map, and each map is updated
    /// once.
    pub fn discard(&mut self, id: &Pin) {
        self.shared.remove(id);
        if let Some(i) = self.positions.remove(id) {
            self.new.remove(i);
            for later in self.positions.values_mut().filter(|at| **at > i) {
                *later -= 1;
            }
        }
    }
    pub fn seal(self) -> (Segment, Vec<Shared>) {
        let shared = self.shared.into_iter();
        let shared = shared.map(|(pin, bytes)| Shared { pin, bytes });
        let mut shared: Vec<_> = shared.collect();
        shared.sort_unstable_by_key(|s| s.pin);
        (Segment::seal(self.new), shared)
    }
}
impl Sink for Stage<'_> {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        let id = pin(&bytes);
        if self.positions.contains_key(&id) || self.shared.contains_key(&id) {
            return id;
        }
        match self.store.length(&id) {
            Ok(Some(_)) => {
                self.shared.insert(id, bytes);
            }
            // If the store cannot tell, a second copy does no harm.
            Ok(None) | Err(_) => {
                self.positions.insert(id, self.new.len());
                self.new.push((id, bytes));
            }
        }
        id
    }
}
impl Objects for Stage<'_> {
    fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        match self.positions.get(id) {
            Some(i) => Ok(Some(&self.new[*i].1)),
            None => self.store.find(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discarded_object_leaves_the_others_where_they_are() {
        let mut store = Store::new();
        store
            .admit(Segment::seal(vec![(pin(b"old"), b"old".to_vec())]))
            .unwrap();
        let bodies: [&[u8]; 4] = [b"a", b"bc", b"old", b"def"];
        for gone in bodies {
            let mut stage = Stage::new(&store);
            let pins = bodies.map(|body| stage.put(body.to_vec()));
            stage.discard(&pin(gone));
            for (pin, body) in pins.iter().zip(bodies) {
                // The store still has its own.
                let expected = (body != gone || body == b"old").then_some(body);
                assert_eq!(stage.get(pin).ok(), expected);
            }
            // It can come back.
            assert_eq!(stage.put(gone.to_vec()), pin(gone));
            assert_eq!(stage.get(&pin(gone)), Ok(gone));
            stage.discard(&pin(gone));
            let (segment, shared) = stage.seal();
            let held = segment::open(segment.bytes(), segment.pin(), Verify::Now).unwrap();
            let held = held
                .iter()
                .map(|e| e.pin)
                .chain(shared.iter().map(|s| s.pin));
            let mut held: Vec<_> = held.collect();
            let mut left: Vec<_> = pins.into_iter().filter(|p| *p != pin(gone)).collect();
            held.sort_unstable();
            left.sort_unstable();
            assert_eq!(held, left);
        }
    }
}
