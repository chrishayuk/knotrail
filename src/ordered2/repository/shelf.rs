//! What a store in memory reads from its repository later on.
use super::{
    files::{connect_safely, Files},
    seal,
    segments::Listing,
    sql,
};
use crate::{
    ordered2::{
        outside::{Found, Source},
        Failure,
    },
    Error, Pin,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    cell::Cell,
    collections::BTreeSet,
    io::ErrorKind,
    iter, mem,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError},
};

/// How often to begin again if a pack was retired and removed just then.
const TRIES: usize = 3;

/// How many more threads than one can read at once.
const OTHERS: usize = 7;

struct Reading {
    /// Apart from that of the repository, so that a store can be read while the
    /// repository writes, and after it was closed.
    db: Connection,
    /// Which state of the database the list describes.
    version: Option<i64>,
    listing: Listing,
    /// Its part of the bytes for the directories of all segments, or None for all that is
    /// read of them.
    room: Option<usize>,
}
impl Reading {
    fn open(files: &Files) -> Result<Self, Failure> {
        let db = connect_safely(&files.file, OpenFlags::empty())?;
        db.pragma_update(None, sql::ONLY_READ, true)?;
        Ok(Self {
            db,
            version: None,
            listing: Listing::default(),
            room: None,
        })
    }
    fn share(&mut self, room: Option<usize>) {
        self.room = room;
        self.listing.share(room);
    }
}
/// Reads the repository as it is at that moment and not as it was when the store
/// was loaded. An object is what its digest says, wherever it lies, so it does
/// not matter that segments were joined or packed meanwhile.
pub(super) struct Shelf {
    files: Files,
    /// Packs that the store has in memory or mapped.
    held: BTreeSet<Pin>,
    reading: Mutex<Reading>,
    /// More of them for threads that read at once. One is opened when all others are taken.
    others: [OnceLock<Mutex<Reading>>; OTHERS],
    room: Mutex<Option<usize>>,
}
thread_local! {
    /// Which of the readings this thread had last. One that goes through a graph finds the
    /// blocks there that it left.
    static LAST: Cell<usize> = const { Cell::new(0) };
}
#[cfg(test)]
thread_local! {
    /// How many objects this thread asked for.
    pub(super) static ASKED: Cell<usize> = const { Cell::new(0) };
}
impl Shelf {
    /// `room` as in [`Listing::share`].
    pub fn open(files: &Files, held: BTreeSet<Pin>, room: Option<usize>) -> Result<Self, Failure> {
        let shelf = Self {
            files: files.clone(),
            held,
            reading: Mutex::new(Reading::open(files)?),
            others: Default::default(),
            room: Mutex::new(room),
        };
        // Whatever is wrong with the list or with a file is said now.
        shelf.with(|_, _| Ok(()))?;
        Ok(shelf)
    }
    /// The readings that are open, in the order in which they are tried.
    fn open_ones(&self) -> impl Iterator<Item = &Mutex<Reading>> {
        iter::once(&self.reading).chain(self.others.iter().map_while(OnceLock::get))
    }
    /// What each may keep of the directories, so that all together keep to the limit.
    fn part(&self) -> Option<usize> {
        let room = *self.room.lock().unwrap_or_else(PoisonError::into_inner);
        room.map(|bytes| bytes / self.open_ones().count())
    }
    /// One that nobody uses now. If there is none and no more can be opened, wait.
    fn take(&self) -> MutexGuard<'_, Reading> {
        fn take((i, one): (usize, &Mutex<Reading>)) -> Option<(usize, MutexGuard<'_, Reading>)> {
            match one.try_lock() {
                Err(TryLockError::WouldBlock) => None,
                Ok(free) => Some((i, free)),
                Err(TryLockError::Poisoned(free)) => Some((i, free.into_inner())),
            }
        }
        let last = LAST.get();
        let mine = self.open_ones().enumerate().nth(last).and_then(take);
        if let Some((i, free)) = mine.or_else(|| self.open_ones().enumerate().find_map(take)) {
            LAST.set(i);
            return free;
        }
        if let Some(i) = self.others.iter().position(|one| one.get().is_none()) {
            // If it cannot be opened, the first one does.
            if let Ok(new) = Reading::open(&self.files) {
                LAST.set(i + 1);
                let new = self.others[i].get_or_init(|| Mutex::new(new));
                return new.lock().unwrap_or_else(PoisonError::into_inner);
            }
        }
        let one = self.open_ones().nth(last).unwrap_or(&self.reading);
        one.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Read in one transaction, with the list as it is there.
    fn with<T>(
        &self,
        mut read: impl FnMut(&Connection, &mut Listing) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let (mut reading, part) = (self.take(), self.part());
        if reading.room != part {
            // Another one was opened since.
            reading.share(part);
        }
        let Reading {
            db,
            version,
            listing,
            room,
        } = &mut *reading;
        let mut tries = 0;
        loop {
            tries += 1;
            let tx = db.unchecked_transaction()?;
            seal::check(&tx)?;
            let now: i64 = tx.query_row(sql::VERSION, [], |r| r.get(0))?;
            let mut run = || {
                if *version != Some(now) {
                    *version = None;
                    let before = mem::take(listing);
                    // What is here can rest on something in a pack that the store has.
                    #[cfg(feature = "dense")]
                    let needs_all = super::changes::are_there(&tx)?;
                    #[cfg(not(feature = "dense"))]
                    let needs_all = false;
                    let is_wanted = |pin: &Pin| needs_all || !self.held.contains(pin);
                    *listing = Listing::read(&tx, &self.files, before, is_wanted)?;
                    listing.share(*room);
                    *version = Some(now);
                }
                read(&tx, listing)
            };
            match run() {
                Err(Failure::Io(e)) if e.kind() == ErrorKind::NotFound && tries < TRIES => {}
                done => return done,
            }
        }
    }
}
/// A store tells no more than this. What it must not do is take a file that
/// could not be read for an object that is not there.
fn told(failure: Failure) -> Error {
    match failure {
        Failure::Graph(e) => e,
        Failure::Io(_) | Failure::Database(_) => Error::Unread,
        Failure::Damaged(_) => Error::Damaged,
        // Only a write says these.
        Failure::Committed(_)
        | Failure::File(_)
        | Failure::Reserved(_)
        | Failure::Unnamed { .. } => Error::Unread,
    }
}
impl Source for Shelf {
    fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        self.with(|db, listing| {
            let found = listing.find(db, id)?;
            found.map(|found| listing.length(db, found)).transpose()
        })
        .map_err(told)
    }
    /// In one transaction. To begin one costs more than to find an object.
    #[cfg(feature = "compute")]
    fn lists(&self, ids: &[Pin]) -> Result<bool, Error> {
        self.with(|db, listing| listing.lists(db, ids))
            .map_err(told)
    }
    fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
        #[cfg(test)]
        ASKED.set(ASKED.get() + 1);
        self.with(|db, listing| listing.read_object(db, id))
            .map_err(told)
    }
    /// In one transaction too.
    fn read_each(&self, ids: &[Pin]) -> Result<Vec<Found>, Error> {
        #[cfg(test)]
        ASKED.set(ASKED.get() + ids.len());
        let read = |db: &Connection, listing: &mut Listing| {
            let one = |id| match listing.read_object(db, id) {
                Err(Failure::Graph(e)) => Ok(Err(e)),
                // This can be a pack that was removed just then.
                Err(failure) => Err(failure),
                Ok(found) => Ok(Ok(found)),
            };
            ids.iter().map(one).collect()
        };
        self.with(read).map_err(told)
    }
    fn hold_directories(&self, room: Option<usize>) {
        *self.room.lock().unwrap_or_else(PoisonError::into_inner) = room;
        let part = self.part();
        for one in self.open_ones() {
            let mut reading = one.lock().unwrap_or_else(PoisonError::into_inner);
            reading.share(part);
        }
    }
    fn size(&self) -> (usize, usize) {
        let reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let held = &reading.listing.0;
        (
            held.iter().map(|held| held.objects).sum(),
            held.iter().map(|held| held.length).sum(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{levels::add_segment, segments::READS, Repository},
        ASKED,
    };
    use crate::{
        ordered2::{
            audit, commit, store::Objects, verify_history, Body, Durability, Edit, Segment, Verify,
        },
        pin,
    };
    use std::{env, fs, process};

    /// **A store without a limit reads no window of a directory twice.** For a while it did,
    /// and opening a session of 100,000 ticks read twelve times as much as v0.9.0.
    #[test]
    fn whoever_sets_no_limit_reads_each_window_once() {
        const MANY: usize = 5_000;
        let body = |n: usize| n.to_le_bytes().to_vec();
        let windows = (32 + 48 * MANY).div_ceil(4_032);
        let dir = env::temp_dir().join(format!("knotrail-shelf-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let mut repo = Repository::create(&dir.join("graph"), Durability::System).unwrap();
        let objects = (0..MANY).map(|n| (pin(&body(n)), body(n))).collect();
        let segment = Segment::seal(objects);
        repo.transact(|tx| add_segment(tx, &segment)).unwrap();
        for (most, is_once) in [
            (None, true),
            (Some(0), false),
            (Some(8 * 4_032 * windows), true),
            (Some(usize::MAX), true),
        ] {
            let mut store = repo.load(Verify::OnRead).unwrap();
            if let Some(most) = most {
                store.hold_at_most(most);
            }
            READS.set(0);
            for n in 0..MANY {
                assert_eq!(store.get(&pin(&body(n))).unwrap(), body(n));
            }
            let read = READS.get();
            assert_eq!(read == windows, is_once, "{most:?}: {read} of {windows}");
            assert!(is_once || read > 10 * windows);
        }
        drop(repo);
        fs::remove_dir_all(&dir).unwrap();
    }
    /// **To check a history reads what its commits share once.** An audit alone keeps nothing,
    /// and for a while the one of every commit read the whole graph again.
    #[test]
    fn a_history_is_checked_without_reading_it_again() {
        let dir = env::temp_dir().join(format!("knotrail-history-{}", process::id()));
        let (repo, tip) = history(&dir);
        let store = repo.load(Verify::OnRead).unwrap();
        let objects = store.size().0;
        ASKED.set(0);
        audit(&store, tip).unwrap();
        let of_one = ASKED.replace(0);
        assert_eq!(verify_history(&store, tip, 100), Ok(COMMITS as usize));
        let of_all = ASKED.get();
        assert!(of_all <= objects, "{of_all} of {objects}");
        // It would show if every commit read its graph.
        assert!(of_all < 4 * of_one, "{of_all} and {of_one} for one");
        fs::remove_dir_all(dir).unwrap();
    }
    /// **With a limit, a history is checked in it (#189).** What the commits share is kept
    /// apart, and read again once that is full. The store itself keeps nothing more.
    #[test]
    fn a_history_is_checked_within_the_limit_of_its_store() {
        let dir = env::temp_dir().join(format!("knotrail-history-held-{}", process::id()));
        let (repo, tip) = history(&dir);
        let unlimited = repo.load(Verify::OnRead).unwrap();
        assert_eq!(verify_history(&unlimited, tip, 100), Ok(COMMITS as usize));
        let unlimited = unlimited.in_memory();
        let mut store = repo.load(Verify::OnRead).unwrap();
        ASKED.set(0);
        audit(&store, tip).unwrap();
        let of_one = ASKED.replace(0);
        store.hold_at_most(64 << 10);
        let before = store.in_memory();
        assert_eq!(verify_history(&store, tip, 100), Ok(COMMITS as usize));
        let of_all = ASKED.get();
        assert_eq!(store.in_memory(), before, "it kept what it read");
        assert!(before < unlimited, "{before} and {unlimited}");
        // A quarter of the limit holds less than one graph, so they are read again.
        assert!(of_all >= 4 * of_one, "{of_all} and {of_one} for one");
        fs::remove_dir_all(dir).unwrap();
    }
    const COMMITS: u64 = 20;
    /// A graph of 5,000 occurrences, and 19 commits that each change one of them.
    fn history(dir: &std::path::Path) -> (Repository, crate::Pin) {
        fs::create_dir(dir).unwrap();
        let mut repo = Repository::create(&dir.join("graph"), Durability::System).unwrap();
        let mut store = crate::ordered2::Store::new();
        let put = |id, origin| Edit::PutNode(id, Body::new("Op", origin, &[]).unwrap());
        let mut tip = None;
        for n in 0..COMMITS {
            let edits: Vec<_> = match n {
                0 => (1..=5_000).map(|id| put(id, 1)).collect(),
                n => vec![put(n * 200, n + 1)],
            };
            let parents: Vec<_> = tip.into_iter().collect();
            let made = commit(&store, &parents, &edits).unwrap();
            repo.publish("main", &made, &[]).unwrap();
            tip = Some(made.admit(&mut store).unwrap());
        }
        (repo, tip.unwrap())
    }
}
