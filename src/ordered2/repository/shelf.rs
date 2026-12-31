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
    collections::BTreeSet,
    io::ErrorKind,
    mem,
    sync::{Mutex, PoisonError},
};

/// How often to begin again if a pack was retired and removed just then.
const TRIES: usize = 3;

struct Reading {
    /// Apart from that of the repository, so that a store can be read while the
    /// repository writes, and after it was closed.
    db: Connection,
    /// Which state of the database the list describes.
    version: Option<i64>,
    listing: Listing,
    /// Bytes for the directories of all segments, or None for all that is read of them.
    room: Option<usize>,
}
/// Reads the repository as it is at that moment and not as it was when the store
/// was loaded. An object is what its digest says, wherever it lies, so it does
/// not matter that segments were joined or packed meanwhile.
pub(super) struct Shelf {
    files: Files,
    /// Packs that the store has in memory or mapped.
    held: BTreeSet<Pin>,
    reading: Mutex<Reading>,
}
impl Shelf {
    /// `room` as in [`Listing::share`].
    pub fn open(files: &Files, held: BTreeSet<Pin>, room: Option<usize>) -> Result<Self, Failure> {
        let db = connect_safely(&files.file, OpenFlags::empty())?;
        db.pragma_update(None, sql::ONLY_READ, true)?;
        let shelf = Self {
            files: files.clone(),
            held,
            reading: Mutex::new(Reading {
                db,
                version: None,
                listing: Listing::default(),
                room,
            }),
        };
        // Whatever is wrong with the list or with a file is said now.
        shelf.with(|_, _| Ok(()))?;
        Ok(shelf)
    }
    /// Read in one transaction, with the list as it is there.
    fn with<T>(
        &self,
        mut read: impl FnMut(&Connection, &mut Listing) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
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
                    *listing =
                        Listing::read(&tx, &self.files, before, |pin| !self.held.contains(pin))?;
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
            let length = |(i, entry): (usize, _)| listing.0[i].length(db, &entry);
            found.map(length).transpose()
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
        self.with(|db, listing| listing.read_object(db, id))
            .map_err(told)
    }
    /// In one transaction too.
    fn read_each(&self, ids: &[Pin]) -> Result<Vec<Found>, Error> {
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
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        reading.room = room;
        reading.listing.share(room);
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
    use super::super::{levels::add_segment, segments::READS, Repository};
    use crate::{
        ordered2::{store::Objects, Durability, Segment, Verify},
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
}
