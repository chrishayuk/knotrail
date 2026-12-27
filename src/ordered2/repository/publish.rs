//! What changes a repository: branches, publications, notes and compaction.
#[cfg(feature = "compute")]
use super::files::connect_safely;
use super::{
    files::Files,
    heads,
    levels::{add_pack, add_segment, drop_segment, settle, LARGEST},
    meta::may_write,
    segments::{packs, Listing},
    sql, tip, Note, Pack, Repository,
};
use crate::{
    database::{sibling, LOG_FILE},
    ordered2::{
        header::Header, history::compact_to, place::Place, segment::Segment, Commit, Failure,
        Graph, Store,
    },
    pin, Error, Pin,
};
#[cfg(feature = "compute")]
use rusqlite::OpenFlags;
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::{
    collections::{BTreeSet, HashSet},
    fs::File,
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
/// Commits that saved sessions name.
#[cfg(feature = "compute")]
fn saved(db: &Connection) -> Result<Vec<Pin>, Failure> {
    crate::compute::tables::named(db).map_err(|failed| match failed {
        crate::compute::tables::Failed::Store(failure) => failure,
        // A damaged log may name something that must not be dropped.
        _ => Error::Invalid.into(),
    })
}
#[cfg(not(feature = "compute"))]
fn saved(_: &Connection) -> Result<Vec<Pin>, Failure> {
    Ok(vec![])
}
#[cfg(feature = "compute")]
fn write_commits(
    tx: &Transaction<'_>,
    files: &Files,
    commits: &[&Commit],
    named: &[Pin],
) -> Result<(), Failure> {
    let mut here = Contents::of(tx, files)?;
    let mut added = HashSet::new();
    for commit in commits {
        if here.has(&commit.pin())? {
            continue;
        }
        if let Some(lacking) = lacking(tx, files, commit)? {
            add_segment(tx, &lacking)?;
        }
        add_segment(tx, commit.segment())?;
        added.insert(commit.pin());
    }
    for pin in named {
        if !added.contains(pin) && !here.has(pin)? {
            return Err(Error::Missing.into());
        }
    }
    if !added.is_empty() {
        settle(tx, files)?;
    }
    Ok(())
}
/// Move a branch to a commit that is here and descends from its tip through first
/// parents, or make it there.
#[cfg(feature = "compute")]
fn advance(tx: &Transaction<'_>, files: &Files, branch: &str, to: Pin) -> Result<(), Failure> {
    let mut here = Contents::of(tx, files)?;
    let Some((tip, commits)) = tip(tx, branch)? else {
        let commits = here.count(to)?;
        return moved(tx.execute(sql::CREATE_HEAD, params![branch, to, commits])?);
    };
    let (mut next, mut steps, mut merges) = (to, 0, false);
    while next != tip {
        let header = Header::decode(&here.listing.get(tx, &next)?)?;
        merges |= header.parents.len() > 1;
        next = *header.parents.first().ok_or(Error::Stale)?;
        steps += 1;
    }
    let commits = match merges {
        true => here.count(to)?,
        false => commits + steps,
    };
    moved(tx.execute(sql::SET_HEAD, params![branch, to, commits])?)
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
        self.transact_as(write)
    }
    /// The same for a caller with refusals of its own.
    fn transact_as<T, E: From<Failure>>(
        &mut self,
        write: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = begin(&mut self.db, &self.place, &self.files)?;
        let out = write(&tx)?;
        tx.commit().map_err(Failure::from)?;
        self.place.check().map_err(Failure::from)?;
        Ok(out)
    }
    /// Write commits that a session learned, move a branch, and write to other
    /// tables, all in one transaction. The commits come in the order in which
    /// they were made. Those that are here already are left out.
    ///
    /// Everything in `named` has to be here afterwards, or this is refused as
    /// [`Error::Missing`]. The branch moves to a commit that descends from its tip,
    /// or is made there. If the tip is elsewhere, this is refused as
    /// [`Error::Stale`].
    #[cfg(feature = "compute")]
    pub(crate) fn save_with<T, E: From<Failure>>(
        &mut self,
        commits: &[&Commit],
        named: &[Pin],
        branch: Option<(&str, Pin)>,
        more: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let files = self.files.clone();
        self.transact_as(|tx| {
            write_commits(tx, &files, commits, named)?;
            if let Some((branch, to)) = branch {
                advance(tx, &files, branch, to)?;
            }
            more(tx)
        })
    }
    /// Read other tables of this database at one moment. Refused inside
    /// [`Self::look`], which lends its own.
    #[cfg(feature = "compute")]
    pub(crate) fn read<T, E: From<Failure>>(
        &self,
        read: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        if self.is_looking() {
            return Err(Failure::from(Error::Unsupported).into());
        }
        self.place.check().map_err(Failure::from)?;
        let tx = self.db.unchecked_transaction().map_err(Failure::from)?;
        read(&tx)
    }
    /// Another connection that only reads, or None for a database in memory.
    #[cfg(feature = "compute")]
    pub(crate) fn reader(&self) -> Result<Option<Connection>, Failure> {
        if !self.can_lend() {
            return Ok(None);
        }
        let db = connect_safely(&self.files.file, OpenFlags::empty())?;
        db.pragma_update(None, sql::ONLY_READ, true)?;
        self.place.check()?;
        Ok(Some(db))
    }
    /// Say in the file what whoever writes to it has to understand.
    #[cfg(feature = "compute")]
    pub(crate) fn add_feature(
        tx: &Transaction<'_>,
        name: &str,
        version: i64,
    ) -> Result<(), Failure> {
        tx.execute(sql::ADD_FEATURE, params![name, version, "write"])?;
        Ok(())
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
    /// commits, and drop what that covers. What nothing names is gone then. A
    /// saved session names every commit that it cannot do without.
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
        self.compact_with(store, limit, |db| {
            let mut all = roots.to_vec();
            all.extend(saved(db)?);
            Ok(all)
        })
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
        // Whatever the durability, since the caller may delete the old packs now.
        File::open(sibling(&self.files.file, LOG_FILE))?.sync_all()?;
        self.place.check()?;
        Ok(pack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{commit, Body, Durability, Edit, Verify};
    use std::{env, fs, io, path::PathBuf, process};

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("knotrail-{name}-{}", process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn put(id: u64) -> Edit {
        Edit::PutNode(id, Body::new("Op", id, &[]).unwrap())
    }
    const TABLE: &str = "CREATE TABLE IF NOT EXISTS other(tip BLOB) STRICT;";
    fn count(repo: &Repository) -> i64 {
        let sql = "SELECT count(*) FROM other";
        repo.db.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    /// A session is saved with the head that it rests on, or neither is.
    #[test]
    fn other_tables_are_written_with_the_head_or_not_at_all() {
        let scratch = Scratch::new("with");
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        repo.transact(|tx| Ok(tx.execute_batch(TABLE)?)).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &[put(1)]).unwrap();
        // The closure sees the head that the same transaction has moved.
        let save = |tx: &Transaction<'_>| -> Result<Pin, Failure> {
            let (tip, commits) = tip(tx, "main")?.ok_or(Error::Missing)?;
            assert_eq!(commits, 1);
            tx.execute("INSERT INTO other VALUES(?1)", [tip])?;
            Ok(tip)
        };
        let saved = repo.publish_with("main", &first, &[], save).unwrap();
        assert_eq!((saved, count(&repo)), (first.pin(), 1));
        let first = first.admit(&mut store).unwrap();
        // It fails after it wrote: the commit is not published either.
        let next = commit(&store, &[first], &[put(2)]).unwrap();
        let refused = repo.publish_with("main", &next, &[], |tx| -> Result<(), _> {
            tx.execute("INSERT INTO other VALUES(x'00')", [])?;
            Err(Error::Limit.into())
        });
        assert!(matches!(refused, Err(Failure::Graph(Error::Limit))));
        assert_eq!((repo.head("main").unwrap(), count(&repo)), (Some(first), 1));
        // The head does not move, so nothing else is written.
        let stale = commit(&store, &[], &[put(3)]).unwrap();
        let refused = repo.publish_with("main", &stale, &[], |tx| {
            Ok(tx.execute("INSERT INTO other VALUES(x'00')", [])?)
        });
        assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
        assert_eq!(count(&repo), 1);
        // A lost file is noticed before anything is asked of the caller.
        fs::remove_file(scratch.0.join("graph")).unwrap();
        let refused = repo.transact(|_| -> Result<(), _> { panic!("too late") });
        assert!(matches!(refused, Err(Failure::Io(e)) if e.kind() == io::ErrorKind::NotFound));
    }
    /// The commits that other tables name are read with the branches.
    #[test]
    fn compaction_reads_the_roots_of_other_tables() {
        let mut repo = Repository::create(":memory:".as_ref(), Durability::System).unwrap();
        let refused = repo.compact_with(&Store::new(), 9, |_| Err(Error::Limit.into()));
        assert!(matches!(refused, Err(Failure::Graph(Error::Limit))));
        let scratch = Scratch::new("named");
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        repo.transact(|tx| Ok(tx.execute_batch(TABLE)?)).unwrap();
        let mut store = Store::new();
        let learned = commit(&store, &[], &[put(1)]).unwrap();
        repo.transact(|tx| {
            add_segment(tx, learned.segment())?;
            Ok(tx.execute("INSERT INTO other VALUES(?1)", [learned.pin()])?)
        })
        .unwrap();
        let learned = learned.admit(&mut store).unwrap();
        let roots = |db: &Connection| -> Result<Vec<Pin>, Failure> {
            Ok(vec![
                db.query_row("SELECT tip FROM other", [], |r| r.get(0))?
            ])
        };
        repo.compact_with(&store, 9, roots).unwrap();
        let kept = repo.load(Verify::Now).unwrap();
        assert!(Graph::open(&kept, learned).unwrap().get(1).is_ok());
        repo.compact(&store, &[], 9).unwrap();
        let kept = repo.load(Verify::Now).unwrap();
        assert!(Graph::open(&kept, learned).is_err());
    }
    /// Between what a compaction lists and what it drops, another one can empty
    /// the table and somebody can publish.
    #[test]
    fn a_compaction_does_not_drop_what_came_in_the_place_of_what_it_listed() {
        let scratch = Scratch::new("place");
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &[put(1)]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let tip = first.admit(&mut store).unwrap();
        let old = Listing::read(&repo.db, &repo.files, Listing::default(), |_| false).unwrap();
        repo.compact(&store, &[], 9).unwrap();
        let second = commit(&store, &[tip], &[put(2)]).unwrap();
        repo.publish("main", &second, &[]).unwrap();
        let drop_old =
            |tx: &Transaction<'_>| old.0.iter().try_for_each(|held| drop_segment(tx, held));
        repo.transact(drop_old).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        assert!(Graph::open(&store, second.pin()).is_ok());
    }
}
