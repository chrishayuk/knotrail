//! What a store in memory reads from its repository later on.
use super::{
    files::{connect_safely, Files},
    seal,
    segments::Listing,
    sql,
};
use crate::{
    ordered2::{outside::Source, Failure},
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
    pub fn open(files: &Files, held: BTreeSet<Pin>) -> Result<Self, Failure> {
        let db = connect_safely(&files.file, OpenFlags::empty())?;
        db.pragma_update(None, sql::ONLY_READ, true)?;
        let shelf = Self {
            files: files.clone(),
            held,
            reading: Mutex::new(Reading {
                db,
                version: None,
                listing: Listing::default(),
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
        let found = self.with(|db, listing| listing.find(db, id));
        Ok(found.map_err(told)?.map(|(_, entry)| entry.len))
    }
    fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
        self.with(|db, listing| listing.read_object(db, id))
            .map_err(told)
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
