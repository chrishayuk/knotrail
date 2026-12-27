//! What changes a repository: branches, publications, notes and compaction.
use super::{
    files::{pack_of, replace, write_new},
    pins, sql, tip, Note, Pack, Repository,
};
use crate::{
    ordered2::{
        history::compact_to, place::directory, segment::Segment, store::Origin, Commit, Failure,
        Store,
    },
    pin, Error, Pin,
};
use rusqlite::{params, Transaction, TransactionBehavior};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufWriter, Write},
};

const WRITE_BUFFER: usize = 1 << 20;

/// Older repositories have no notes, and only reading one must not change it.
fn add_notes(tx: &Transaction<'_>, notes: &[Note]) -> rusqlite::Result<()> {
    if notes.is_empty() {
        return Ok(());
    }
    tx.execute_batch(sql::NOTE_SCHEMA)?;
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
impl Repository {
    fn write(&mut self) -> Result<Transaction<'_>, Failure> {
        self.place.check()?;
        let mode = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(mode)?)
    }
    /// Start a branch at the current tip of another one.
    pub fn branch(&mut self, name: &str, from: &str) -> Result<Pin, Failure> {
        let tx = self.write()?;
        let start = tip(&tx, from)?.ok_or(Error::Missing)?;
        moved(tx.execute(sql::CREATE_HEAD, params![name, start])?)?;
        tx.commit()?;
        self.place.check()?;
        Ok(start)
    }
    /// Start a branch at any commit that was published here, however long ago.
    /// Editing the past goes this way, since a branch only moves forward.
    ///
    /// The store tells where the commit is kept. A commit that is only in the
    /// store, such as a trial, is refused as missing. So is one that a
    /// compaction moved since the store was loaded. Load it again then.
    pub fn branch_at(
        &mut self,
        name: &str,
        commit: Pin,
        store: &Store<'_>,
    ) -> Result<Pin, Failure> {
        // The identity of something else in the store is no commit.
        crate::ordered2::Graph::open(store, commit)?;
        let origin = store.segment_of(&commit).ok_or(Error::Missing)?;
        let tx = self.write()?;
        if !tx.query_row(sql::HAS_SEGMENT, [origin], |r| r.get(0))? {
            return Err(Error::Missing.into());
        }
        moved(tx.execute(sql::CREATE_HEAD, params![name, commit])?)?;
        tx.commit()?;
        self.place.check()?;
        Ok(commit)
    }
    /// Append a commit's segment and advance the branch from the commit's
    /// first parent, or create it for a parentless commit. Both or neither.
    ///
    /// Whatever the commit shares with something that was never published here,
    /// such as a trial in the same store, is written as well. A merge is refused
    /// as missing a parent unless its other parents are published. If they are,
    /// but a compaction came since, load the store and merge again.
    ///
    /// Notes about the commit are kept with it. The store in memory does not
    /// change. To read the commit there, follow this with [`Commit::admit`].
    pub fn publish(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        let segment = commit.segment();
        let lacking = self.lacking(commit)?;
        self.advance(branch, commit, |tx| {
            add_notes(tx, notes)?;
            for segment in lacking.iter().chain([segment]) {
                tx.execute(sql::ADD_SEGMENT, params![segment.pin(), segment.bytes()])?;
            }
            Ok(())
        })
    }
    /// What a commit needs beyond its segment and its first parent, and nobody
    /// published here. Refuses a merge with a parent that is not published.
    ///
    /// Later writes cannot make the answer wrong. A branch only moves forward and
    /// is never removed, so whatever was published stays reachable, and
    /// compaction drops a segment only into a pack that has all of it. If
    /// branches could be removed, this would have to run inside the write.
    fn lacking(&self, commit: &Commit) -> Result<Option<Segment>, Failure> {
        let has = |query: &str, pin: &Pin| -> Result<bool, Failure> {
            Ok(self.db.query_row(query, [pin], |r| r.get(0))?)
        };
        let mut known: BTreeMap<Origin, bool> = BTreeMap::new();
        let mut is_here = |origin: Origin| -> Result<bool, Failure> {
            if let Some(is_here) = known.get(&origin) {
                return Ok(*is_here);
            }
            let found = match origin {
                Some(pin) => has(sql::HAS_SEGMENT, &pin)?,
                None => false,
            };
            known.insert(origin, found);
            Ok(found)
        };
        for (parent, origin) in commit.others() {
            if !is_here(*origin)? && !has(sql::HAS_TIP, parent)? {
                return Err(Error::Missing.into());
            }
        }
        let mut lacking = vec![];
        for shared in commit.shared() {
            if !is_here(shared.origin)? {
                lacking.push((shared.pin, shared.bytes.clone()));
            }
        }
        Ok((!lacking.is_empty()).then(|| Segment::seal(lacking)))
    }
    /// Keep notes without publishing a commit. An equal note is kept once.
    pub fn add_notes(&mut self, notes: &[Note]) -> Result<(), Failure> {
        let tx = self.write()?;
        add_notes(&tx, notes)?;
        tx.commit()?;
        Ok(self.place.check()?)
    }
    /// The content of all notes of one kind, oldest first. A damaged one is an
    /// error.
    pub fn notes(&self, kind: &str) -> Result<Vec<Vec<u8>>, Failure> {
        let mut notes = vec![];
        if self
            .db
            .query_row(sql::HAS_NOTES, [], |r| r.get::<_, i64>(0))?
            == 0
        {
            return Ok(notes);
        }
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
        let lacking = self.lacking(commit)?;
        let segments = lacking.iter().chain([commit.segment()]);
        let packs = segments.map(|segment| {
            self.install(|out| {
                out.write_all(segment.bytes())?;
                Ok(segment.pin())
            })
        });
        let packs = packs.collect::<Result<Vec<_>, _>>()?;
        self.advance(branch, commit, |tx| {
            add_notes(tx, notes)?;
            for pack in &packs {
                tx.execute(sql::ADD_PACK, [pack.pin])?;
            }
            Ok(())
        })
    }
    fn advance(
        &mut self,
        branch: &str,
        commit: &Commit,
        add: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<()>,
    ) -> Result<Pin, Failure> {
        let pin = commit.pin();
        let tx = self.write()?;
        add(&tx)?;
        moved(match commit.parents().first() {
            Some(parent) => tx.execute(sql::MOVE_HEAD, params![branch, pin, parent])?,
            None => tx.execute(sql::CREATE_HEAD, params![branch, pin])?,
        })?;
        tx.commit()?;
        self.place.check()?;
        Ok(pin)
    }
    /// Write a complete pack under its final name before any row names it.
    fn install(
        &self,
        fill: impl FnOnce(&mut BufWriter<File>) -> Result<Pin, Failure>,
    ) -> Result<Pack, Failure> {
        let pack = write_new(&self.file, replace, |_, file| {
            let mut out = BufWriter::with_capacity(WRITE_BUFFER, file);
            let pin = fill(&mut out)?;
            let path = pack_of(&self.file, pin);
            let pack = Pack { pin, path };
            out.into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()?;
            Ok((pack.path.clone(), pack))
        })?;
        File::open(directory(&self.file))?.sync_all()?;
        Ok(pack)
    }
    /// Pack all history reachable from every branch and drop what it covers.
    ///
    /// Publications may continue meanwhile. They stay in SQLite until the
    /// next compaction. Commit identities do not change. The store must hold
    /// every current head.
    ///
    /// The database file does not shrink. SQLite uses the space again.
    pub fn compact(&mut self, store: &Store<'_>, limit: usize) -> Result<Pack, Failure> {
        let (segments, packs, tips) = {
            let tx = self.db.unchecked_transaction()?;
            let mut stmt = tx.prepare(sql::HEADS)?;
            let tips = stmt
                .query_map([], |r| r.get(1))?
                .collect::<Result<Vec<Pin>, _>>()?;
            (pins(&tx, sql::SEGMENT_PINS)?, pins(&tx, sql::PACKS)?, tips)
        };
        let pack = self.install(|out| compact_to(store, &tips, limit, out))?;
        let tx = self.write()?;
        // Drop only what was listed above, never something published since.
        for (query, covered) in [(sql::DROP_SEGMENT, segments), (sql::DROP_PACK, packs)] {
            for pin in covered {
                tx.execute(query, [pin])?;
            }
        }
        tx.execute(sql::ADD_PACK, [pack.pin])?;
        tx.commit()?;
        self.place.check()?;
        Ok(pack)
    }
}
