//! What changes a repository: branches, publications, notes and compaction.
use super::{
    files::Files,
    heads,
    levels::{add_pack, add_segment, drop_segment, settle, LARGEST},
    meta::may_write,
    segments::{packs, Listing},
    sql, tip, Note, Pack, Repository,
};
use crate::{
    ordered2::{
        header::Header, history::compact_to, place::Place, segment::Segment, Commit, Failure,
        Graph, Store,
    },
    pin, Error, Pin,
};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::{
    collections::{BTreeSet, HashSet},
    io::Write,
};

fn add_notes(tx: &Transaction<'_>, notes: &[Note]) -> rusqlite::Result<()> {
    if notes.is_empty() {
        return Ok(());
    }
    let mut add = tx.prepare(sql::ADD_NOTE)?;
    for note in notes {
        add.execute(params![note.kind, pin(&note.data), note.data])?;
    }
    Ok(())
}
/// A head write that matched no row lost a race or named a taken branch.
fn moved(rows: usize) -> Result<(), Failure> {
    match rows {
        1 => Ok(()),
        _ => Err(Error::Stale.into()),
    }
}
/// Every write begins here, and ends with another look at the files.
fn begin<'d>(
    db: &'d mut Connection,
    place: &Place,
    files: &Files,
) -> Result<Transaction<'d>, Failure> {
    place.check()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    may_write(&tx, &files.file)?;
    Ok(tx)
}
/// What is in the repository, for a transaction that writes.
struct Contents<'t> {
    tx: &'t Transaction<'t>,
    listing: Listing,
}
impl<'t> Contents<'t> {
    fn of(tx: &'t Transaction<'t>, files: &Files) -> Result<Self, Failure> {
        let listing = Listing::read(tx, files, Listing::default(), |_| true)?;
        Ok(Self { tx, listing })
    }
    fn has(&mut self, id: &Pin) -> Result<bool, Failure> {
        Ok(self.listing.find(self.tx, id)?.is_some())
    }
    /// How many commits this one reaches, itself included.
    fn count(&mut self, commit: Pin) -> Result<i64, Failure> {
        let (mut seen, mut todo) = (HashSet::from([commit]), vec![commit]);
        while let Some(next) = todo.pop() {
            let header = Header::decode(&self.listing.get(self.tx, &next)?)?;
            todo.extend(header.parents.into_iter().filter(|pin| seen.insert(*pin)));
        }
        Ok(seen.len() as i64)
    }
}
/// What a commit needs beyond its segment and its first parent, and nobody
/// published here. Refuses a merge with a parent that is not published.
fn lacking(
    tx: &Transaction<'_>,
    files: &Files,
    commit: &Commit,
) -> Result<Option<Segment>, Failure> {
    let others = commit.parents().get(1..).unwrap_or_default();
    if others.is_empty() && commit.shared().is_empty() {
        return Ok(None);
    }
    let mut here = Contents::of(tx, files)?;
    for parent in others {
        if !here.has(parent)? {
            return Err(Error::Missing.into());
        }
    }
    let mut lacking = vec![];
    for shared in commit.shared() {
        if !here.has(&shared.pin)? {
            lacking.push((shared.pin, shared.bytes.clone()));
        }
    }
    Ok((!lacking.is_empty()).then(|| Segment::seal(lacking)))
}
impl Repository {
    /// Write to other tables of this database, all of it or nothing.
    ///
    /// `write` gets the open transaction after it is clear that the files are
    /// still those that were opened, and that this version may write to them.
    /// If it fails, nothing was written.
    pub(crate) fn transact<T>(
        &mut self,
        write: impl FnOnce(&Transaction<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let tx = begin(&mut self.db, &self.place, &self.files)?;
        let out = write(&tx)?;
        tx.commit()?;
        self.place.check()?;
        Ok(out)
    }
    /// Start a branch at the current tip of another one.
    pub fn branch(&mut self, name: &str, from: &str) -> Result<Pin, Failure> {
        self.transact(|tx| {
            let (start, commits) = tip(tx, from)?.ok_or(Error::Missing)?;
            moved(tx.execute(sql::CREATE_HEAD, params![name, start, commits])?)?;
            Ok(start)
        })
    }
    /// Start a branch at any commit that was published here, however long ago.
    /// Editing the past goes this way, since a branch only moves forward.
    ///
    /// A commit that is only in the store, such as a trial, is refused as
    /// missing. This reads every commit before it, to count them.
    pub fn branch_at(
        &mut self,
        name: &str,
        commit: Pin,
        store: &Store<'_>,
    ) -> Result<Pin, Failure> {
        // The identity of something else in the store is no commit.
        Graph::open(store, commit)?;
        let files = self.files.clone();
        self.transact(|tx| {
            let commits = Contents::of(tx, &files)?.count(commit)?;
            moved(tx.execute(sql::CREATE_HEAD, params![name, commit, commits])?)?;
            Ok(commit)
        })
    }
    /// Append a commit's segment and advance the branch from the commit's
    /// first parent, or create it for a parentless commit. Both or neither.
    ///
    /// Whatever the commit shares with something that was never published here,
    /// such as a trial in the same store, is written as well. A merge is refused
    /// as missing a parent unless its other parents are published. Publishing one
    /// counts the commits behind it, and so reads all of them.
    ///
    /// Every sixteenth commit joins small segments, and now and then larger
    /// ones, so it takes longer. A segment of more than 16 MiB goes to a pack as
    /// with [`Self::publish_packed`].
    ///
    /// Notes about the commit are kept with it. The store in memory does not
    /// change. To read the commit there, follow this with [`Commit::admit`].
    pub fn publish(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        let is_packed = commit.segment().bytes().len() > LARGEST;
        self.publish_as(branch, commit, notes, is_packed, |_| Ok(()))?;
        Ok(commit.pin())
    }
    /// Like [`Self::publish`], and write to other tables in the same
    /// transaction. `more` runs when the head has moved. If it fails, the commit
    /// is not published either.
    // The saved session of v0.9 is its first caller outside the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn publish_with<T>(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
        more: impl FnOnce(&Transaction<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let is_packed = commit.segment().bytes().len() > LARGEST;
        self.publish_as(branch, commit, notes, is_packed, more)
    }
    /// Keep notes without publishing a commit. An equal note is kept once.
    pub fn add_notes(&mut self, notes: &[Note]) -> Result<(), Failure> {
        self.transact(|tx| Ok(add_notes(tx, notes)?))
    }
    /// The content of all notes of one kind, oldest first. A damaged one is an
    /// error.
    pub fn notes(&self, kind: &str) -> Result<Vec<Vec<u8>>, Failure> {
        let mut notes = vec![];
        let mut stmt = self.db.prepare(sql::NOTES)?;
        for row in stmt.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (expected, data): (Pin, Vec<u8>) = row?;
            if pin(&data) != expected {
                return Err(Error::Invalid.into());
            }
            notes.push(data);
        }
        Ok(notes)
    }
    /// Like [`Repository::publish`], with the segment written straight to a pack
    /// file. Use it for a first import, or whenever a segment is many
    /// megabytes, which SQLite would write twice.
    pub fn publish_packed(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        self.publish_as(branch, commit, notes, true, |_| Ok(()))?;
        Ok(commit.pin())
    }
    fn publish_as<T>(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
        is_packed: bool,
        more: impl FnOnce(&Transaction<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let segment = commit.segment();
        let pack = is_packed.then(|| {
            self.files.install(|out| {
                out.write_all(segment.bytes())?;
                Ok(segment.pin())
            })
        });
        let pack = pack.transpose()?;
        let files = self.files.clone();
        self.transact(|tx| {
            if let Some(lacking) = lacking(tx, &files, commit)? {
                add_segment(tx, &lacking)?;
            }
            match &pack {
                Some(pack) => add_pack(tx, pack)?,
                None => add_segment(tx, segment)?,
            }
            add_notes(tx, notes)?;
            let pin = commit.pin();
            moved(match commit.parents().first() {
                Some(parent) => tx.execute(sql::MOVE_HEAD, params![branch, pin, parent])?,
                None => tx.execute(sql::CREATE_HEAD, params![branch, pin, 1])?,
            })?;
            if commit.parents().len() > 1 {
                let commits = Contents::of(tx, &files)?.count(pin)?;
                tx.execute(sql::COUNT_HEAD, params![branch, commits])?;
            }
            settle(tx, &files)?;
            more(tx)
        })
    }
    /// Pack all history reachable from every branch and from these further
    /// commits, and drop what that covers. What nothing names is gone then.
    ///
    /// Publications may continue meanwhile. They stay in SQLite until the
    /// next compaction. Commit identities do not change. The store must hold
    /// every current head.
    ///
    /// The database file does not shrink. SQLite uses the space again.
    pub fn compact(
        &mut self,
        store: &Store<'_>,
        roots: &[Pin],
        limit: usize,
    ) -> Result<Pack, Failure> {
        self.compact_with(store, limit, |_| Ok(roots.to_vec()))
    }
    /// The same with commits that other tables of the database name. `roots`
    /// reads them at the moment for which the branches are read too, so nobody
    /// can add one in between that is then dropped.
    pub(crate) fn compact_with(
        &mut self,
        store: &Store<'_>,
        limit: usize,
        roots: impl FnOnce(&Connection) -> Result<Vec<Pin>, Failure>,
    ) -> Result<Pack, Failure> {
        let (segments, old, tips) = {
            let tx = self.db.unchecked_transaction()?;
            // A compaction for nothing would take long.
            may_write(&tx, &self.files.file)?;
            let mut tips: BTreeSet<Pin> = heads(&tx)?.into_iter().map(|(_, tip, _)| tip).collect();
            tips.extend(roots(&tx)?);
            let segments = Listing::read(&tx, &self.files, Listing::default(), |_| false)?;
            (segments, packs(&tx, &self.files)?, Vec::from_iter(tips))
        };
        let pack = self
            .files
            .install(|out| compact_to(store, &tips, limit, out))?;
        self.transact(|tx| {
            // Drop only what was listed above, never something published since.
            for held in &segments.0 {
                drop_segment(tx, held)?;
            }
            for old in old {
                tx.execute(sql::DROP_PACK, [old.pin])?;
            }
            add_pack(tx, &pack)
        })?;
        Ok(pack)
    }
}
