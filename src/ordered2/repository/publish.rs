//! What changes a repository: branches, publications, notes and compaction.
#[cfg(feature = "compute")]
use super::files::connect_safely;
#[cfg(not(feature = "compute"))]
use super::soundness;
use super::{
    files::Files,
    heads,
    levels::{add_pack, add_segment, drop_segment, settle, LARGEST},
    meta::may_write,
    notes, seal,
    segments::{packs, Listing},
    shelf::Shelf,
    sql, Note, Pack, Repository,
};
#[cfg(feature = "dense")]
use crate::ordered2::schema::Derived;
use crate::{
    database::{sibling, LOG_FILE},
    ordered2::{
        header::Header, history::Walk, outside::Outside, place::Place, segment::Segment, Commit,
        Damage, Failure, Graph, Store,
    },
    Error, Pin,
};
#[cfg(feature = "compute")]
use rusqlite::ErrorCode;
#[cfg(feature = "compute")]
use rusqlite::OpenFlags;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::{self, Write},
};
#[cfg(feature = "compute")]
use {
    super::{
        pages::Written,
        seen::{Left, Seen},
    },
    std::mem,
};

/// A branch, and the commit that it is to name.
#[cfg(feature = "compute")]
type Named<'n> = Option<(&'n str, Pin)>;
/// A new branch, the commit that it is to name, and whether another name will do if that one
/// is taken. If not, it is refused as [`Error::Stale`].
#[cfg(feature = "compute")]
type Kept<'n> = Option<(&'n str, Pin, bool)>;
fn install(files: &Files, segment: &Segment, made: &mut Vec<Pack>) -> Result<Pack, Failure> {
    files.install(made, |out| {
        out.write_all(segment.bytes())?;
        Ok(segment.pin())
    })
}
/// What was written for a commit before the transaction that publishes it.
#[derive(Default)]
struct Ready {
    #[cfg(feature = "dense")]
    large: Option<super::changes::Large>,
    made: Vec<Pack>,
}
/// Every write begins here, and ends with a new seal and another look at the files.
fn begin<'d>(
    db: &'d mut Connection,
    place: &Place,
    files: &Files,
) -> Result<Transaction<'d>, Failure> {
    place.check()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    seal::check(&tx)?;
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
    /// Whether it is found. If not, writing it again does no harm.
    fn has(&mut self, id: &Pin) -> Result<bool, Failure> {
        Ok(self.listing.find(self.tx, id)?.is_some())
    }
    /// Whether it is not there, for whoever refuses something for that reason. A damaged
    /// directory that could hide it is an error.
    fn lacks(&mut self, id: &Pin) -> Result<bool, Failure> {
        Ok(self.listing.find_surely(self.tx, id)?.is_none())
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
/// Add what is new in a commit, in the form that this repository has for it.
fn add_commit(tx: &Transaction<'_>, files: &Files, commit: &Commit) -> Result<(), Failure> {
    #[cfg(feature = "dense")]
    if super::changes::add_commit(tx, files, commit)? {
        return Ok(());
    }
    let _ = files;
    add_segment(tx, commit.segment())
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
        if here.lacks(parent)? {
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
pub(super) fn saved(db: &Connection) -> Result<Vec<Pin>, Failure> {
    crate::compute::tables::named(db)
}
#[cfg(not(feature = "compute"))]
pub(super) fn saved(_: &Connection) -> Result<Vec<Pin>, Failure> {
    Ok(vec![])
}
/// The objects of the indexes that saved sessions open with, without those that are lost
/// or damaged. A session that runs reads its index on use and cannot go on without it. So
/// one that only could not be read just now is an error, and is not left out.
#[cfg(feature = "compute")]
fn indexes(db: &Connection, store: &Store<'_>) -> Result<Vec<Segment>, Failure> {
    use crate::compute::{tables, DeclaredIndex};
    let pins: BTreeSet<Pin> = tables::indexes(db)?.into_iter().collect();
    let extract = |pin| DeclaredIndex::open(store, pin)?.extract();
    let mut found = vec![];
    for pin in pins {
        match extract(pin) {
            Ok(segment) => found.push(segment),
            Err(Error::Unread) => return Err(Error::Unread.into()),
            Err(_) => {}
        }
    }
    Ok(found)
}
#[cfg(not(feature = "compute"))]
fn indexes(_: &Connection, _: &Store<'_>) -> Result<Vec<Segment>, Failure> {
    Ok(vec![])
}
/// The first thing that SQLite finds wrong in the whole file, and whether that is only in
/// what `Sessions::forget_results` can repair.
#[cfg(feature = "compute")]
pub(super) fn damage(tx: &Transaction<'_>) -> Result<Option<(String, bool)>, Failure> {
    crate::compute::tables::damage(tx)
}
#[cfg(not(feature = "compute"))]
pub(super) fn damage(tx: &Transaction<'_>) -> Result<Option<(String, bool)>, Failure> {
    let found = soundness::whole(tx)?;
    Ok(found.into_iter().next().map(|said| (said, false)))
}
#[cfg(feature = "compute")]
fn is_harm<T>(done: &Result<T, Failure>) -> bool {
    matches!(done, Err(Failure::Database(e))
        if e.sqlite_error_code() == Some(ErrorCode::DatabaseCorrupt))
}
/// Returns a commit of `named` that is neither here nor among these.
#[cfg(feature = "compute")]
fn write_commits(
    tx: &Transaction<'_>,
    files: &Files,
    commits: &[&Commit],
    named: &[Pin],
    made: &mut Vec<Pack>,
) -> Result<Option<Pin>, Failure> {
    let mut here = Contents::of(tx, files)?;
    let (mut added, mut exact) = (HashSet::new(), None);
    for commit in commits {
        if here.has(&commit.pin())? {
            continue;
        }
        if added.is_empty() {
            exact = Listing::check(tx, commits.len())?;
        }
        if let Some(lacking) = lacking(tx, files, commit)? {
            add_segment(tx, &lacking)?;
        }
        add_commit(tx, files, commit)?;
        added.insert(commit.pin());
    }
    for pin in named {
        if !added.contains(pin) && here.lacks(pin)? {
            return Ok(Some(*pin));
        }
    }
    if !added.is_empty() {
        settle(tx, files, exact, made)?;
    }
    Ok(None)
}
/// Write commits that a session learned and move its branch.
#[cfg(feature = "compute")]
fn write_learned<E: From<Failure>>(
    tx: &Transaction<'_>,
    files: &Files,
    (commits, made): (&[&Commit], &mut Vec<Pack>),
    (named, absent): (&[Pin], impl FnOnce(Pin) -> E),
    (branch, kept): (Named<'_>, Kept<'_>),
) -> Result<(), E> {
    if let Some(pin) = write_commits(tx, files, commits, named, made)? {
        return Err(absent(pin));
    }
    if let Some((branch, to)) = branch {
        advance(tx, files, branch, to)?;
    }
    if let Some((branch, at, is_any)) = kept {
        let mut here = Contents::of(tx, files)?;
        if here.lacks(&at)? {
            return Err(absent(at));
        }
        let commits = here.count(at)?;
        match is_any {
            true => heads::start_free(tx, branch, (at, commits))?,
            false => heads::start(tx, branch, (at, commits))?,
        }
    }
    Ok(())
}
/// Move a branch to a commit that is here and descends from its tip through first
/// parents, or make it there.
#[cfg(feature = "compute")]
fn advance(tx: &Transaction<'_>, files: &Files, branch: &str, to: Pin) -> Result<(), Failure> {
    let mut here = Contents::of(tx, files)?;
    if here.lacks(&to)? {
        return Err(Error::Missing.into());
    }
    let Some(from) = heads::tip(tx, branch)? else {
        let commits = here.count(to)?;
        return heads::start(tx, branch, (to, commits));
    };
    let (tip, commits) = from;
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
    heads::advance(tx, branch, from, (to, commits))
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
        let done = self.transact_as(write);
        // SQLite met a broken page. A later write may take others and not notice.
        #[cfg(feature = "compute")]
        if is_harm(&done) {
            self.check_once(damage);
        }
        done
    }
    /// Make sure of a transaction that stopped naming packs. Whatever the durability, since
    /// the caller may delete them now.
    pub(super) fn sync_log(&self) -> Result<(), Failure> {
        self.committed(|| {
            File::open(sibling(&self.files.file, LOG_FILE))?.sync_all()?;
            self.place.check()
        })
    }
    /// Do what is left after a transaction was committed. The caller has to be able to
    /// tell a failure from one that left everything as it was.
    fn committed(&self, rest: impl FnOnce() -> io::Result<()>) -> Result<(), Failure> {
        #[cfg(feature = "compute")]
        self.checked.set(None);
        rest().map_err(|e| Failure::Committed(Box::new(e.into())))
    }
    /// The same for a caller with refusals of its own.
    fn transact_as<T, E: From<Failure>>(
        &mut self,
        write: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.is_writable()?;
        let tx = begin(&mut self.db, &self.place, &self.files)?;
        #[cfg(feature = "compute")]
        self.seen
            .renew(&tx, self.place.log())
            .map_err(Failure::from)?;
        let out = write(&tx)?;
        seal::renew(&tx)?;
        #[cfg(feature = "compute")]
        if self.seen.is_strange(&tx, self.place.log()) {
            if let Some((said, false)) = damage(&tx)? {
                drop(tx);
                self.give_up(&said);
                return Err(Failure::File(said).into());
            }
        }
        tx.commit().map_err(Failure::from)?;
        #[cfg(feature = "compute")]
        self.seen.look(&self.db, self.place.log());
        self.committed(|| self.place.check())?;
        Ok(out)
    }
    /// Write commits that a session learned, move a branch, and write to other
    /// tables, all in one transaction. The commits come in the order in which
    /// they were made. Those that are here already are left out.
    ///
    /// Everything in `named` has to be here afterwards, or this is refused by what
    /// comes with it. The branch moves to a commit that descends from its tip,
    /// or is made there. If the tip is elsewhere, this is refused as
    /// [`Error::Stale`]. The second branch is made at a commit that is here, so that a
    /// compaction keeps it. If its name is taken, a number is added.
    #[cfg(feature = "compute")]
    pub(crate) fn save_with<T, E: From<Failure>>(
        &mut self,
        commits: &[&Commit],
        (named, absent): (&[Pin], impl FnOnce(Pin) -> E),
        (branch, kept): (Named<'_>, Kept<'_>),
        more: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        // Nobody says here what this changes.
        self.seen.forget();
        let (files, mut made) = (self.files.clone(), vec![]);
        let out = self.transact_as(|tx| {
            write_learned(
                tx,
                &files,
                (commits, &mut made),
                (named, absent),
                (branch, kept),
            )?;
            more(tx)
        });
        out.inspect_err(|_| self.discard(&made))
    }
    /// The same for the save of a session. `more` gets what is known from the save before it
    /// and says what this one leaves. `again` is the last thing before the commit: it gets
    /// what the transaction has written over, refuses it if something is lost, and says
    /// whether what is remembered of the pages still holds.
    #[cfg(feature = "compute")]
    pub(crate) fn save_seen<T, E: From<Failure>>(
        &mut self,
        commits: &[&Commit],
        named: (&[Pin], impl FnOnce(Pin) -> E),
        branches: (Named<'_>, Kept<'_>),
        more: impl FnOnce(&Transaction<'_>, &Seen) -> Result<(T, Left), E>,
        again: impl FnOnce(&Transaction<'_>, &T, Written) -> Result<bool, E>,
    ) -> Result<T, E> {
        self.is_writable()?;
        let (files, mut made) = (self.files.clone(), vec![]);
        let mut seen = mem::take(&mut self.seen);
        let (db, place, log) = (&mut self.db, &self.place, self.place.log());
        let save = || {
            let tx = begin(db, place, &files)?;
            seen.renew(&tx, log).map_err(Failure::from)?;
            write_learned(&tx, &files, (commits, &mut made), named, branches)?;
            let (out, left) = more(&tx, &seen)?;
            seal::renew(&tx)?;
            if let Some(written) = seen.written(&tx, log, left.read) {
                if !again(&tx, &out, written)? {
                    seen.lose_map();
                }
            }
            #[cfg(test)]
            seen.meet_refusal()?;
            tx.commit().map_err(Failure::from)?;
            Ok((out, left))
        };
        let done = save();
        let done = match done {
            Ok((out, left)) => {
                seen.keep(&self.db, log, left);
                let whole = self.committed(|| self.place.check());
                whole.map(|()| out).map_err(E::from)
            }
            Err(refused) => {
                seen.doubt();
                Err(refused)
            }
        };
        self.seen = seen;
        done.inspect_err(|_| self.discard(&made))
    }
    /// Keep the new objects of something that belongs to no commit, and write to
    /// other tables.
    #[cfg(feature = "compute")]
    pub(crate) fn keep_with<T, E: From<Failure>>(
        &mut self,
        (pin, segment): (Pin, &Segment),
        more: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let (files, mut made) = (self.files.clone(), vec![]);
        self.seen.forget();
        let out = self.transact_as(|tx| {
            if !Contents::of(tx, &files)?.has(&pin)? {
                let exact = Listing::check(tx, 1)?;
                add_segment(tx, segment)?;
                settle(tx, &files, exact, &mut made)?;
            }
            more(tx)
        });
        out.inspect_err(|_| self.discard(&made))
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
        seal::check(&tx)?;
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
    /// Let the file grow no more, as if the disk were full.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn stay_this_long(&self) -> rusqlite::Result<()> {
        let pages: i64 = self.db.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        let limit = format!("PRAGMA max_page_count={pages}");
        self.db.query_row(&limit, [], |_| Ok(()))
    }
    /// Let a database in memory write its packs beside this file.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn pack_beside(&mut self, file: std::path::PathBuf) {
        self.files.file = file;
    }
    /// Start a branch at the current tip of another one.
    pub fn branch(&mut self, name: &str, from: &str) -> Result<Pin, Failure> {
        self.transact(|tx| {
            let head = heads::tip(tx, from)?.ok_or(Error::Missing)?;
            heads::start(tx, name, head)?;
            Ok(head.0)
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
            let mut here = Contents::of(tx, &files)?;
            if here.lacks(&commit)? {
                return Err(Error::Missing.into());
            }
            let commits = here.count(commit)?;
            heads::start(tx, name, (commit, commits))?;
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
    ///
    /// Segments that are out of order in the database, or whose beginning is not found,
    /// are refused as [`Damage::Segments`] before anything is written, and
    /// [`Self::recover`] can put them in order. Every sixteenth time segments are joined,
    /// and all parts have to be exactly those of the segments before. If a page of them is
    /// there twice, this is refused from then on. Of the branches only this one is
    /// compared. If the list is damaged elsewhere, this can still succeed: the branch has
    /// moved, and [`Self::branches`] and [`Self::head`] refuse the list as before.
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
    /// Keep notes without publishing a commit. An equal note is kept once. If the
    /// index of the notes is damaged, it can be there twice, and none is lost. A kind
    /// that begins with `knotrail.` is refused as [`Failure::Reserved`], here and
    /// by every other call that takes notes.
    ///
    /// If the last note is not the one that has to be last, the list is out of order or
    /// not whole, and this is refused as [`Damage::Notes`] before anything is written.
    /// If only others have changed places, this succeeds: the note is there, and
    /// [`Self::notes`] refuses the list as before.
    pub fn add_notes(&mut self, notes: &[Note]) -> Result<(), Failure> {
        notes::may_say(notes)?;
        self.transact(|tx| notes::add(tx, notes))
    }
    /// The content of all notes of one kind, oldest first. A damaged one is an
    /// error.
    pub fn notes(&self, kind: &str) -> Result<Vec<Vec<u8>>, Failure> {
        self.sealed(|db| notes::of(db, kind))
    }
    /// Like [`Repository::publish`], with the segment written straight to a pack
    /// file. Use it for a first import, or whenever a segment is many
    /// megabytes, which SQLite would write twice. A repository with dense packs gets
    /// another one, so its name is not the pin of the segment. Others can write while
    /// the packs are written. Only if somebody compacts or drops an index meanwhile, they can
    /// have to be written again under the write lock.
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
        notes::may_say(notes)?;
        #[cfg(feature = "dense")]
        let ready = self.prepare(branch, commit, is_packed);
        #[cfg(not(feature = "dense"))]
        let ready = Ready::default();
        self.publish_ready(branch, commit, notes, (is_packed, ready), more)
    }
    /// Write the packs of a large commit as changes before others have to wait. **If that
    /// fails for any reason, nothing is ready.** Then all of it is done under the lock, which
    /// says what is wrong.
    #[cfg(feature = "dense")]
    fn prepare(&self, branch: &str, commit: &Commit, is_packed: bool) -> Ready {
        let mut ready = Ready::default();
        let Some(parent) = commit.parents().first().filter(|_| is_packed) else {
            return ready;
        };
        // What it shares with the store is only in the repository once the lock is taken,
        // and the list of its edits can name it then. Made ready without it, the commit
        // would be written otherwise than under the lock.
        if !commit.shared().is_empty() {
            return ready;
        }
        if self.is_writable().is_err() || self.place.check().is_err() {
            return ready;
        }
        let made = &mut ready.made;
        let written = self.sealed(|db| {
            let is_there = heads::tip(db, branch)?.is_some_and(|(tip, _)| tip == *parent);
            if !is_there || !super::dense::is_allowed(db)? {
                return Ok(None);
            }
            super::changes::write_large(db, &self.files, (commit, true), made).map(Some)
        });
        ready.large = written.ok().flatten();
        ready
    }
    fn publish_ready<T>(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
        (is_packed, ready): (bool, Ready),
        more: impl FnOnce(&Transaction<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let segment = commit.segment();
        let mut made = ready.made;
        #[cfg(feature = "dense")]
        let is_dense = match is_packed
            .then(|| super::dense::is_allowed(&self.db))
            .transpose()
        {
            Ok(allowed) => allowed == Some(true),
            Err(error) => {
                // What was made ready is named nowhere.
                self.discard(&made);
                return Err(error);
            }
        };
        #[cfg(not(feature = "dense"))]
        let is_dense = false;
        // The first one has no changes, and its pack can be written before others have to wait.
        #[cfg(feature = "dense")]
        let is_changed = is_dense && !commit.parents().is_empty();
        // Somebody can have compacted into the usual form meanwhile, which this keeps to.
        #[cfg(feature = "dense")]
        let mut is_left = !made.is_empty() && (ready.large.is_none() || !is_changed);
        #[cfg(not(feature = "dense"))]
        let is_changed = false;
        let pack = (is_packed && !is_changed)
            .then(|| match is_dense {
                #[cfg(feature = "dense")]
                true => (self.files)
                    .install(&mut made, |out| super::import::write_segment(segment, out)),
                _ => install(&self.files, segment, &mut made),
            })
            .transpose();
        let pack = match pack {
            Ok(pack) => pack,
            Err(error) => {
                self.discard(&made);
                return Err(error);
            }
        };
        let files = self.files.clone();
        let out = self.transact(|tx| {
            let exact = Listing::check(tx, usize::from(!is_packed))?;
            if let Some(lacking) = lacking(tx, &files, commit)? {
                add_segment(tx, &lacking)?;
            }
            // Said before the work that can be left of a large commit.
            #[cfg(feature = "dense")]
            if let Some(parent) = commit.parents().first().filter(|_| is_changed) {
                let now = heads::tip(tx, branch)?;
                let is_there = now.is_some_and(|(tip, _)| tip == *parent);
                is_there.then_some(()).ok_or(Error::Stale)?;
            }
            #[cfg(feature = "dense")]
            if is_dense {
                // A compaction can have ended it meanwhile.
                super::dense::begin(tx)?;
            }
            match &pack {
                Some(pack) => add_pack(tx, pack)?,
                #[cfg(feature = "dense")]
                None if is_changed => {
                    let is_named = match &ready.large {
                        Some(large) => large.add(tx, &files)?,
                        None => false,
                    };
                    if !is_named {
                        // Somebody compacted meanwhile, or it could not be made ready.
                        is_left = !made.is_empty();
                        let large =
                            super::changes::write_large(tx, &files, (commit, false), &mut made)?;
                        let is_named = large.add(tx, &files)?;
                        is_named.then_some(()).ok_or(Error::Invalid)?;
                    }
                }
                None => add_commit(tx, &files, commit)?,
            }
            notes::add(tx, notes)?;
            let pin = commit.pin();
            if let Some(parent) = commit.parents().first() {
                let from = heads::tip(tx, branch)?.filter(|(tip, _)| tip == parent);
                let from = from.ok_or(Error::Stale)?;
                let commits = match commit.parents().len() {
                    // It reaches one commit more than before.
                    1 => from.1 + 1,
                    _ => Contents::of(tx, &files)?.count(pin)?,
                };
                heads::advance(tx, branch, from, (pin, commits))?;
            } else {
                heads::start(tx, branch, (pin, 1))?;
            }
            settle(tx, &files, exact, &mut made)?;
            more(tx)
        });
        // Packs that were made ready in vain are named nowhere.
        #[cfg(feature = "dense")]
        if is_left && out.is_ok() {
            self.discard(&made);
        }
        out.inspect_err(|_| self.discard(&made))
    }
    /// Remove packs that a failed write has made itself, see [`Files::install`]. Best
    /// effort. If the repository is damaged, the rows do not say what is needed, and all
    /// of them stay. One too many does no harm.
    ///
    /// Somebody else may have written one with the same content and be about to
    /// name it. That happens inside a write transaction, which looks for the
    /// file. So does this, and whichever comes second notices the other.
    pub(super) fn discard(&mut self, made: &[Pack]) {
        let mut remove = || -> Result<(), Failure> {
            self.place.check()?;
            let immediate = TransactionBehavior::Immediate;
            let tx = self.db.transaction_with_behavior(immediate)?;
            seal::check(&tx)?;
            let used = packs(&tx, &self.files)?;
            for pack in made {
                if used.iter().all(|used| used.pin != pack.pin) {
                    fs::remove_file(&pack.path)?;
                }
            }
            Ok(())
        };
        if !made.is_empty() {
            let _ = remove();
        }
    }
    /// Refuse a compaction or a backup of a damaged file. Every later write is refused too, unless it
    /// can be the one that repairs this.
    pub(super) fn refuse(&self, (said, can_repair): (String, bool)) -> Failure {
        if !can_repair {
            self.give_up(&said);
        }
        Failure::File(said)
    }
    /// Pack all history reachable from every branch and from these further
    /// commits, and drop everything else. What nothing names is gone then. A saved
    /// session names every commit that it cannot do without.
    ///
    /// **Save every running session before a compaction,** also before one by another
    /// process. Nothing in the file names the graphs of a correction that is not saved, so
    /// they can go. If the store of that session has a limit ([`Store::hold_at_most`]), its
    /// next call can be refused as [`Error::Incomplete`]. Nothing saved is lost, and a save
    /// cures it.
    ///
    /// Publications may continue meanwhile. What they need stays in SQLite until
    /// the next compaction. Commit identities do not change. The store must hold
    /// every current head.
    ///
    /// The database file does not shrink. SQLite uses the space again.
    ///
    /// **SQLite checks the whole database first,** in the transaction that then drops the
    /// rest. That takes longer the larger it is, and others wait with their writes.
    /// Whatever it finds, this is refused as [`Failure::File`] and writes nothing. Then the
    /// parts are compared with the segments. If they are not exactly those, it is refused as
    /// [`Damage::Segments`]. If only the order of rows or an index is wrong,
    /// [`Self::recover`] is a way out.
    ///
    /// If an index was left out (feature `dense`), this is refused as
    /// [`Error::Unindexed`]. Build it first.
    ///
    /// The index that a saved session opens with is kept, unless it is lost or damaged. If
    /// it could not be read just then, this is refused as [`Error::Unread`] and writes
    /// nothing. Try again.
    pub fn compact(
        &mut self,
        store: &Store<'_>,
        roots: &[Pin],
        limit: usize,
    ) -> Result<Pack, Failure> {
        let mut packs = self.compact_as(store, roots, limit, false)?;
        Ok(packs.remove(0))
    }
    pub(super) fn compact_as(
        &mut self,
        store: &Store<'_>,
        roots: &[Pin],
        limit: usize,
        is_dense: bool,
    ) -> Result<Vec<Pack>, Failure> {
        self.compact_with(store, (limit, is_dense), |db| {
            let mut all = roots.to_vec();
            all.extend(saved(db)?);
            Ok(all)
        })
    }
    /// The same with commits that other tables of the database name. `roots`
    /// reads them at the moment for which the branches are read too. It is asked
    /// twice: before the pack is written, and in the transaction that drops the
    /// rest. **It must only read.** The second walk goes through another
    /// connection, which does not see what this transaction wrote.
    ///
    /// Meanwhile somebody can name what only the segments to be dropped hold: a
    /// commit without a branch, or an object that a new commit has in common with
    /// one. So the second time everything is walked that is named by then, on
    /// from where the first walk ended, and what the pack lacks is written beside
    /// it. No other writer comes in between. Afterwards the repository has at least
    /// what is reachable. A root that was named only the first time stays in the
    /// pack until the next compaction, with everything below it. So whatever the
    /// repository has, it has with everything below, and that is why a publication
    /// need not write an object that it finds there.
    pub(crate) fn compact_with(
        &mut self,
        store: &Store<'_>,
        (limit, is_dense): (usize, bool),
        mut roots: impl FnMut(&Connection) -> Result<Vec<Pin>, Failure>,
    ) -> Result<Vec<Pack>, Failure> {
        let mut named = |db: &Connection| -> Result<Vec<Pin>, Failure> {
            let tips = heads::all(db)?.into_iter().map(|(_, tip, _)| tip);
            Ok(tips.chain(roots(db)?).collect())
        };
        #[cfg(not(feature = "dense"))]
        debug_assert!(!is_dense);
        self.is_writable()?;
        let tips = {
            let tx = self.db.unchecked_transaction()?;
            // A compaction for nothing would take long.
            let tips = seal::check(&tx)
                .and_then(|()| may_write(&tx, &self.files.file))
                .and_then(|()| packs(&tx, &self.files))
                .and_then(|_| Listing::check_found(&tx))
                .and_then(|_| named(&tx));
            tips.map_err(|failure| match damage(&tx) {
                Ok(Some(found)) => self.refuse(found),
                _ => failure,
            })?
        };
        #[cfg(feature = "dense")]
        let without: Vec<_> = Derived::ALL
            .into_iter()
            .filter(|derived| store.may_lack(derived.map()))
            .collect();
        #[cfg(feature = "dense")]
        if !is_dense && !without.is_empty() {
            // Nobody else could read it.
            return Err(Error::Unindexed.into());
        }
        let mut walk = Walk::default();
        #[cfg(feature = "dense")]
        {
            walk.without.clone_from(&without);
            walk.is_dense = is_dense;
        }
        let order = walk.add(store, &tips, limit)?;
        let mut made = vec![];
        let mut packed = vec![];
        #[cfg(feature = "dense")]
        let mut lists = None;
        #[cfg(feature = "dense")]
        let mut has_places = false;
        #[cfg(feature = "dense")]
        if is_dense {
            lists = match super::changes::short_lists(store, &order.edits) {
                // A list is written whole if the graph behind it cannot be read.
                Err(Failure::Graph(e)) if e != Error::Unread => None,
                lists => lists?,
            };
            // Each pack names the occurrences of the graphs by place, in a table of its own,
            // so that an index can still go by itself.
            // The keys of all commits, with repeats, and sorted and made once for all packs.
            let places = store.node_keys(&order.nodes());
            let places = places.and_then(|keys| Ok(crate::ordered2::dense::table_of(keys)?));
            let places = match places {
                Ok(places) => places,
                Err(e) => {
                    self.discard(&made);
                    return Err(e);
                }
            };
            // Each index has a pack of its own, so that it can go.
            for part in [None].into_iter().chain(Derived::ALL.map(Some)) {
                if part.is_some_and(|derived| without.contains(&derived)) {
                    continue;
                }
                let mut ids = order.of(part);
                if let (None, Some((_, lists))) = (part, &lists) {
                    ids.retain(|id| !lists.contains(id));
                }
                has_places |= !places.is_empty();
                let pack = (self.files).install(&mut made, |out| {
                    store.pack_dense(&ids, &order.bases, &places, out)
                });
                match pack {
                    Ok(pack) => packed.push(pack),
                    Err(e) => {
                        self.discard(&made);
                        return Err(e);
                    }
                }
            }
        }
        #[cfg(feature = "dense")]
        let has_lists = lists.is_some();
        #[cfg(feature = "dense")]
        if let Some((bytes, _)) = lists {
            match super::changes::install(&self.files, &bytes, &mut made) {
                Ok(pack) => packed.push(pack),
                Err(e) => {
                    self.discard(&made);
                    return Err(e);
                }
            }
        }
        if !is_dense {
            packed.push((self.files).install(&mut made, |out| store.pack(&order.pins, out))?);
        }
        let mut found = None;
        let (files, can_lend) = (self.files.clone(), self.can_lend());
        let done = self.transact(|tx| {
            // Dropping rows of a damaged tree can give back pages of another one. Nobody
            // else writes between this and what follows.
            if let Some(damage) = damage(tx)? {
                let said = damage.0.clone();
                found = Some(damage);
                return Err(Failure::File(said));
            }
            let tips = named(tx)?;
            let mut rest = None;
            // Another connection sees what this one does, since nothing was
            // written yet. A database in memory has no other writers.
            let mut now = Store::new();
            if can_lend {
                // Whatever limit the caller has, this one is gone soon.
                now.read_from(Outside::new(Shelf::open(&files, BTreeSet::new(), Some(0))?));
            }
            let now = if can_lend { &now } else { store };
            #[cfg(feature = "dense")]
            if super::derived::left_out(tx)?
                .iter()
                .any(|d| !without.contains(d))
                && !walk.has(&tips)
            {
                // A new commit may lack what the others here have.
                return Err(Error::Stale.into());
            }
            let indexes = indexes(tx, now)?;
            if !walk.has(&tips) {
                let order = walk.add(now, &tips, limit)?;
                let mut bytes = vec![];
                let pin = now.pack(&order.pins, &mut bytes)?;
                rest = Some(Segment::from_parts(pin, bytes));
            }
            // Again, since others could write meanwhile.
            let listing = Listing::to_write(tx)?;
            let exact = listing.check_parts(tx)?;
            for held in &listing.0 {
                drop_segment(tx, held, &exact)?;
            }
            for old in packs(tx, &files)? {
                let dropped = tx.execute(sql::DROP_PACK, [old.pin])?;
                seal::one_row(dropped, Damage::Repository)?;
            }
            #[cfg(feature = "dense")]
            {
                match is_dense {
                    true => super::dense::begin(tx)?,
                    false => super::dense::end(tx)?,
                }
                super::dense::places(tx, has_places)?;
                // No chunk needs another segment any more.
                super::changes::end(tx)?;
                if has_lists {
                    super::changes::begin(tx, true)?;
                }
            }
            #[cfg(feature = "dense")]
            super::derived::say(tx, &without)?;
            for pack in &packed {
                add_pack(tx, pack)?;
            }
            for index in &indexes {
                add_segment(tx, index)?;
            }
            match rest {
                Some(rest) if rest.bytes().len() > LARGEST => {
                    let pack = install(&files, &rest, &mut made)?;
                    add_pack(tx, &pack)
                }
                Some(rest) => add_segment(tx, &rest),
                None => Ok(()),
            }
        });
        if let Some(found) = found {
            self.discard(&made);
            return Err(self.refuse(found));
        }
        done.inspect_err(|_| self.discard(&made))?;
        self.sync_log()?;
        Ok(packed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{commit, verify_history, Body, Durability, Edit, Verify};
    use std::{env, path::PathBuf, process};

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
            let (tip, commits) = heads::tip(tx, "main")?.ok_or(Error::Missing)?;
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
        let refused = repo.compact_with(&Store::new(), (9, false), |_| Err(Error::Limit.into()));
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
        repo.compact_with(&store, (9, false), roots).unwrap();
        let kept = repo.load(Verify::Now).unwrap();
        assert!(Graph::open(&kept, learned).unwrap().get(1).is_ok());
        repo.compact(&store, &[], 9).unwrap();
        let kept = repo.load(Verify::Now).unwrap();
        assert!(Graph::open(&kept, learned).is_err());
    }
    /// Somebody else writes after a compaction has read what is named, and before
    /// it drops the rest. What is named by then has to be there afterwards.
    /// `learned` is a commit that only the segments to be dropped hold.
    fn race(name: &str, act: fn(&mut Repository, &Store<'_>, Pin, Pin) -> Result<Pin, Failure>) {
        let scratch = Scratch::new(name);
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &[put(1)]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let first = first.admit(&mut store).unwrap();
        let learned = commit(&store, &[first], &[put(2), put(3)]).unwrap();
        let learned = learned.admit(&mut store).unwrap();
        // A caller named it once, as a session does.
        repo.compact(&store, &[learned], 9).unwrap();
        let mut tip = None;
        let racing = |_: &Connection| {
            if tip.is_none() {
                let mut other = Repository::open(&file, Durability::System)?;
                tip = Some(act(&mut other, &store, first, learned)?);
            }
            Ok(vec![])
        };
        repo.compact_with(&store, (9, false), racing).unwrap();
        let now = repo.load(Verify::Now).unwrap();
        assert!(repo
            .branches()
            .unwrap()
            .iter()
            .any(|(_, at)| Some(*at) == tip));
        for (_, tip) in repo.branches().unwrap() {
            verify_history(&now, tip, 9).unwrap();
        }
        repo.check_heads(&now, 9).unwrap();
    }
    /// Somebody else does something after a large commit was made ready, and before it is
    /// published. Gives what became of it, with whether what was ready could be used.
    #[cfg(feature = "dense")]
    fn race_large(
        name: &str,
        act: impl FnOnce(&mut Repository, &Store<'_>, Pin, &[Pack]),
    ) -> (Result<(), Failure>, bool) {
        use crate::ordered2::EdgeDecl;
        const LIMIT: usize = 1_000;
        const ALL: u64 = 400;
        let scratch = Scratch::new(name);
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let of = |id: u64, n: u64| EdgeDecl {
            id: id + 1_000,
            target: 1 + (id * 7 + n) % ALL,
            port: 0,
            weight: 1.0,
            body: Body::new("Use", 1, &[]).unwrap(),
        };
        let nodes = (1..=ALL).map(put);
        let uses = (1..=ALL).map(|id| Edit::SetRow(id, vec![of(id, 0)]));
        let first = commit(&Store::new(), &[], &nodes.chain(uses).collect::<Vec<_>>()).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact_dense(&store, &[], LIMIT).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        let edits: Vec<_> = (1..=ALL)
            .step_by(40)
            .map(|id| Edit::ReplaceEdge(of(id, 1)))
            .collect();
        let next = commit(&store, &[first.pin()], &edits).unwrap();

        let ready = repo.prepare("main", &next, true);
        let made = ready.made.clone();
        let large = ready.large.as_ref().unwrap();
        assert!(large.has_changes() && made.len() == 2);
        // Nobody has to wait for it, and nothing is named yet.
        let mut other = Repository::open(&file, Durability::System).unwrap();
        other.transact(|_| Ok(())).unwrap();
        assert_eq!(repo.head("main").unwrap(), Some(first.pin()));
        act(&mut other, &store, first.pin(), &made);

        let out = repo.publish_ready("main", &next, &[], (true, ready), |_| Ok(()));
        let named = repo.packs().unwrap();
        let is_named = |pack: &Pack| named.iter().any(|named| named.pin == pack.pin);
        // What was made in vain is not left.
        assert!(made
            .iter()
            .all(|pack| is_named(pack) || !pack.path.exists()));
        let now = repo.load(Verify::Now).unwrap();
        for (_, tip) in repo.branches().unwrap() {
            verify_history(&now, tip, LIMIT).unwrap();
        }
        assert!(repo.damaged_blocks().unwrap().is_empty());
        if out.is_ok() {
            assert_eq!(repo.head("main").unwrap(), Some(next.pin()));
        }
        (out, made.iter().all(is_named))
    }
    /// A large commit, published made ready or all of it under the lock. Gives the packs
    /// and the features that the repository names afterwards.
    #[cfg(feature = "dense")]
    fn large_commit(name: &str, is_shared: bool, is_ready: bool) -> Vec<String> {
        use crate::ordered2::EdgeDecl;
        const ALL: u64 = 400;
        let scratch = Scratch::new(name);
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let of = |id: u64, n: u64| EdgeDecl {
            id: id + 1_000,
            target: 1 + (id * 7 + n) % ALL,
            port: 0,
            weight: 1.0,
            body: Body::new("Use", 1, &[]).unwrap(),
        };
        let nodes = (1..=ALL).map(put);
        let uses = (1..=ALL).map(|id| Edit::SetRow(id, vec![of(id, 0)]));
        let first = commit(&Store::new(), &[], &nodes.chain(uses).collect::<Vec<_>>()).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact_dense(&store, &[], 1_000).unwrap();
        let mut store = repo.load(Verify::Now).unwrap();
        let next = match is_shared {
            // The store has objects of a commit that was never published, which this one
            // makes again.
            true => {
                let edits: Vec<_> = (2_000..2_300).map(put).collect();
                let other = commit(&store, &[first.pin()], &edits).unwrap();
                other.admit(&mut store).unwrap();
                let more: Vec<_> = edits.into_iter().chain([put(900)]).collect();
                commit(&store, &[first.pin()], &more).unwrap()
            }
            false => {
                let edits = (1..=ALL).step_by(40).map(|id| Edit::ReplaceEdge(of(id, 1)));
                commit(&store, &[first.pin()], &edits.collect::<Vec<_>>()).unwrap()
            }
        };
        assert_eq!(next.shared().is_empty(), !is_shared);
        let ready = match is_ready {
            true => repo.prepare("main", &next, true),
            false => Ready::default(),
        };
        repo.publish_ready("main", &next, &[], (true, ready), |_| Ok(()))
            .unwrap();
        let now = repo.load(Verify::Now).unwrap();
        verify_history(&now, next.pin(), 1_000).unwrap();
        use sha2::{Digest, Sha256};
        let digest = |bytes: &[u8]| format!("{:x?}", Sha256::digest(bytes).as_slice());
        // A pin names the directory of a pack, not all of its bytes.
        let mut named: Vec<_> = (repo.packs().unwrap().iter())
            .map(|pack| {
                let bytes = fs::read(&pack.path).unwrap();
                let (pin, length) = (pack.pin, pack.length);
                format!("pack {pin:?} {length} {} {}", pack.objects, digest(&bytes))
            })
            .collect();
        // A segment is in parts, one after another from its first.
        let rows = "SELECT level, pin, length, objects, part FROM knotrail_segment";
        let mut rows = repo.db.prepare(rows).unwrap();
        let rows = rows.query_map([], |row| {
            let (level, pin) = (row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?);
            let (length, objects) = (row.get::<_, i64>(2)?, row.get::<_, i64>(3)?);
            Ok((level, pin, length, objects, row.get::<_, i64>(4)?))
        });
        let rows: Vec<_> = rows.unwrap().map(Result::unwrap).collect();
        for (level, pin, length, objects, first) in rows {
            let parts = usize::try_from(length)
                .unwrap()
                .div_ceil(super::super::segments::PART);
            let last = first + i64::try_from(parts).unwrap();
            let all = "SELECT data FROM knotrail_part WHERE part >= ?1 AND part < ?2 ORDER BY part";
            let mut parts = repo.db.prepare(all).unwrap();
            let data = parts.query_map([first, last], |row| row.get::<_, Vec<u8>>(0));
            let data: Vec<u8> = data.unwrap().flat_map(Result::unwrap).collect();
            assert_eq!(i64::try_from(data.len()).unwrap(), length);
            let data = digest(&data);
            named.push(format!("segment {level} {pin:?} {length} {objects} {data}"));
        }
        named.sort();
        let mut features = repo.db.prepare(sql::FEATURES).unwrap();
        let features = features
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap();
        named.extend(features.map(|name| format!("feature {}", name.unwrap())));
        named
    }
    /// Made ready or not, a large commit is written byte for byte the same, also when the
    /// store already has objects of it.
    #[cfg(feature = "dense")]
    #[test]
    fn a_large_commit_made_ready_is_what_is_written_under_the_lock() {
        for is_shared in [false, true] {
            let ready = large_commit("same-ready", is_shared, true);
            let locked = large_commit("same-locked", is_shared, false);
            assert_eq!(ready, locked, "shared: {is_shared}");
            let segments = ready.iter().filter(|named| named.starts_with("segment"));
            assert_eq!(segments.count() > 0, is_shared, "{ready:?}");
            // Its edits are kept as a short list in both.
            assert!(
                ready.iter().any(|named| named == "feature lists"),
                "{ready:?}"
            );
        }
    }
    #[cfg(feature = "dense")]
    #[test]
    fn a_large_commit_is_ready_before_others_have_to_wait() {
        let (out, is_used) = race_large("ready", |_, _, _, _| ());
        assert!(out.is_ok() && is_used);
    }
    #[cfg(feature = "dense")]
    #[test]
    fn others_can_write_while_a_large_commit_is_made_ready() {
        let (out, is_used) = race_large("branch", |other, store, tip, _| {
            other.branch("side", "main").unwrap();
            let edits = [put(900)];
            let side = commit(store, &[tip], &edits).unwrap();
            other.publish("side", &side, &[]).unwrap();
        });
        assert!(out.is_ok() && is_used);
    }
    #[cfg(feature = "dense")]
    #[test]
    fn a_compaction_while_a_large_commit_is_made_ready_loses_nothing() {
        for is_dense in [true, false] {
            let (out, is_used) = race_large("compacted", |other, store, _, _| {
                match is_dense {
                    true => other.compact_dense(store, &[], 9).map(drop),
                    false => other.compact(store, &[], 9).map(drop),
                }
                .unwrap();
            });
            // The graph of its parent is still there, in other packs. In the usual form there
            // is no place for what was ready, and it is written again.
            assert!(out.is_ok() && is_used == is_dense, "{out:?}");
        }
    }
    /// Its changes of that index rest on chunks that are gone, so it is made again.
    #[cfg(feature = "dense")]
    #[test]
    fn an_index_that_goes_while_a_large_commit_is_made_ready() {
        let (out, is_used) = race_large("dropped", |other, _, _, _| {
            assert_eq!(other.drop_index(Derived::Incoming).unwrap().len(), 1);
        });
        assert!(out.is_ok() && !is_used, "{out:?}");
    }
    #[cfg(feature = "dense")]
    #[test]
    fn a_large_commit_that_came_too_late_leaves_nothing() {
        let (out, is_used) = race_large("late", |other, store, tip, _| {
            let edits = [put(900)];
            let first = commit(store, &[tip], &edits).unwrap();
            other.publish("main", &first, &[]).unwrap();
        });
        assert!(matches!(out, Err(Failure::Graph(Error::Stale))) && !is_used);
    }
    #[cfg(feature = "dense")]
    #[test]
    fn a_pack_that_was_made_ready_and_is_gone_is_not_named() {
        let (out, is_used) = race_large("gone", |_, _, _, made| {
            fs::remove_file(&made[1].path).unwrap();
        });
        assert!(out.is_err() && !is_used, "{out:?}");
    }
    /// It is found in the transaction that would drop the rest, and not only before.
    #[test]
    fn damage_done_during_a_compaction_refuses_it_and_leaves_no_pack() {
        let scratch = Scratch::new("race-damage");
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &[put(1)]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        first.admit(&mut store).unwrap();
        let packs = || {
            let all = fs::read_dir(&scratch.0).unwrap();
            let names = all.map(|entry| entry.unwrap().file_name());
            let packs = names.filter(|name| name.to_string_lossy().ends_with(".pack"));
            packs.count()
        };
        let damaging = |also: &'static str| {
            let file = file.clone();
            move |_: &Connection| {
                let row = "PRAGMA ignore_check_constraints=1;
                    INSERT INTO knotrail_note(kind,pin,data) VALUES('a',x'00',x'00');";
                let db = Connection::open(&file)?;
                db.execute_batch("DELETE FROM knotrail_note")?;
                db.execute_batch(&format!("{row}{also}"))?;
                Ok(vec![])
            }
        };
        let refused = repo.compact_with(&store, (9, false), damaging(""));
        assert!(matches!(refused, Err(Failure::File(_))), "{refused:?}");
        assert_eq!(packs(), 0);
        let next = repo.branch("other", "main");
        assert!(matches!(next, Err(Failure::File(_))), "{next:?}");
        drop(repo);

        // The list loses a pack that is in use, and the new one would have its name. The
        // seal finds that before SQLite is asked.
        let heal = Connection::open(&file).unwrap();
        heal.execute_batch("DELETE FROM knotrail_note").unwrap();
        let mut repo = Repository::open(&file, Durability::System).unwrap();
        repo.compact(&store, &[], 9).unwrap();
        let refused = repo.compact_with(&store, (9, false), damaging("DELETE FROM knotrail_pack"));
        let is_named = matches!(refused, Err(Failure::Damaged(Damage::Repository)));
        assert!(is_named, "{refused:?}");
        assert_eq!(packs(), 1);
    }
    /// Whoever refuses something because a commit is not here has compared the directories
    /// before that could hide it. One that is in no pack is still said to be missing.
    #[test]
    fn a_commit_that_a_damaged_pack_hides_is_not_refused_as_missing() {
        let scratch = Scratch::new("hidden");
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let mut made = |edits: &[Edit], repo: &mut Repository| {
            let next = commit(&store, &[], edits).unwrap();
            let name = format!("at {}", edits.len());
            repo.publish(&name, &next, &[]).unwrap();
            next.admit(&mut store).unwrap()
        };
        let one = made(&[put(1)], &mut repo);
        let hidden = made(&[put(1), put(2)], &mut repo);
        let unknown = commit(&store, &[], &[put(7)]).unwrap();
        let unknown = unknown.admit(&mut store).unwrap();
        let pack = repo.compact(&store, &[], 9).unwrap();
        let mut bytes = fs::read(&pack.path).unwrap();
        let at = bytes.windows(32).position(|pin| pin == hidden).unwrap();
        bytes[at + 31] ^= 1;
        fs::write(&pack.path, bytes).unwrap();

        type Way<'w> = &'w dyn Fn(&mut Repository, Pin) -> Result<(), Failure>;
        let merge = |repo: &mut Repository, pin| {
            let merge = commit(&store, &[one, pin], &[put(9)])?;
            repo.publish("at 1", &merge, &[]).map(drop)
        };
        #[cfg(feature = "compute")]
        let files = repo.files.clone();
        #[cfg(feature = "compute")]
        let move_to =
            |repo: &mut Repository, pin| repo.transact(|tx| advance(tx, &files, "moved", pin));
        #[cfg(feature = "compute")]
        let absent = |_: Pin| Failure::from(Error::Missing);
        #[cfg(feature = "compute")]
        let name_it = |repo: &mut Repository, pin| {
            repo.save_with(&[], (&[pin], absent), (None, None), |_| Ok(()))
        };
        #[cfg(feature = "compute")]
        let keep_it = |repo: &mut Repository, pin| {
            repo.save_with(
                &[],
                (&[], absent),
                (None, Some(("kept", pin, true))),
                |_| Ok(()),
            )
        };
        let branch = |repo: &mut Repository, pin| repo.branch_at("made", pin, &store).map(drop);
        let ways: &[(&str, Way<'_>)] = &[
            ("merge", &merge),
            #[cfg(feature = "compute")]
            ("advance", &move_to),
            #[cfg(feature = "compute")]
            ("named", &name_it),
            #[cfg(feature = "compute")]
            ("kept", &keep_it),
            ("branch_at", &branch),
        ];
        let before = repo.branches().unwrap();
        for (way, act) in ways {
            let refused = act(&mut repo, hidden).unwrap_err();
            let is_damaged = matches!(refused, Failure::Graph(Error::Damaged));
            assert!(is_damaged, "{way}: {refused:?}");
        }
        // With a whole pack all of them say what is missing.
        let whole = repo.compact(&store, &[], 9).unwrap();
        assert_eq!(whole.pin, pack.pin);
        for (way, act) in ways {
            let refused = act(&mut repo, unknown).unwrap_err();
            let is_missing = matches!(refused, Failure::Graph(Error::Missing));
            assert!(is_missing, "{way}: {refused:?}");
        }
        assert_eq!(repo.branches().unwrap(), before);
    }
    #[test]
    fn a_branch_made_during_a_compaction_keeps_its_commits() {
        race("race-branch", |other, store, _, learned| {
            other.branch_at("kept", learned, store)
        });
    }
    #[test]
    fn a_commit_that_was_there_already_can_be_published_during_a_compaction() {
        race("race-again", |other, store, first, learned| {
            let again = commit(store, &[first], &[put(2), put(3)])?;
            assert_eq!(again.pin(), learned);
            other.publish("main", &again, &[])
        });
    }
    #[test]
    fn a_merge_published_during_a_compaction_keeps_both_parents() {
        race("race-merge", |other, store, first, learned| {
            other.publish("main", &commit(store, &[first, learned], &[put(4)])?, &[])
        });
    }
    /// It is new and on top of a head. Only some of its objects are not.
    #[test]
    fn a_commit_that_shares_objects_can_be_published_during_a_compaction() {
        race("race-share", |other, store, first, learned| {
            let next = commit(store, &[first], &[put(3), put(2)])?;
            assert!(next.pin() != learned && !next.shared().is_empty());
            other.publish("main", &next, &[])
        });
    }
    /// A pack that is in use already, under the same name.
    #[test]
    fn a_pack_can_be_published_again_during_a_compaction() {
        race("race-pack", |other, store, first, learned| {
            let again = commit(store, &[first], &[put(2), put(3)])?;
            assert_eq!(again.pin(), learned);
            other.publish_packed("main", &again, &[])
        });
    }
    /// **A compaction reads the chunks behind a list once for it, and once to write them.** For
    /// a while it read them three times for the list alone. The leaves of `N` are read once
    /// more for the table of places, and here they are less than half of all objects.
    #[cfg(feature = "dense")]
    #[test]
    fn a_compaction_does_not_read_for_each_step_of_a_list() {
        use super::super::shelf::ASKED;
        use crate::ordered2::{EdgeDecl, Store};
        const NODES: u64 = 20_000;
        const COMMITS: u64 = 40;
        let scratch = Scratch::new("lists-once");
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let named = |id, origin| Edit::PutNode(id, Body::new("Op", origin, &[]).unwrap());
        let edge = |owner: u64, weight| EdgeDecl {
            id: owner,
            target: owner % NODES + 1,
            port: 0,
            weight,
            body: Body::new("USES", 1, &[]).unwrap(),
        };
        let first: Vec<_> = (1..=NODES)
            .map(|id| named(id, 1))
            .chain((1..=NODES).map(|id| Edit::SetRow(id, vec![edge(id, 1.0)])))
            .collect();
        let made = commit(&store, &[], &first).unwrap();
        repo.publish("main", &made, &[]).unwrap();
        let mut tip = made.admit(&mut store).unwrap();
        repo.compact_dense(&store, &[], 1_000).unwrap();
        for n in 1..=COMMITS {
            let at = |k: u64| (n * 7_919 + k * 997) % NODES + 1;
            let edits: Vec<_> = (0..40)
                .map(|k| match k % 2 {
                    0 => named(at(k), n + 1),
                    _ => Edit::ReplaceEdge(edge(at(k), 1.0 + n as f64)),
                })
                .collect();
            let made = commit(&store, &[tip], &edits).unwrap();
            repo.publish("main", &made, &[]).unwrap();
            tip = made.admit(&mut store).unwrap();
        }
        let store = repo.load(Verify::OnRead).unwrap();
        let objects = store.size().0;
        ASKED.set(0);
        repo.compact_dense(&store, &[], 1_000).unwrap();
        let asked = ASKED.get();
        eprintln!("asked {asked} of {objects}");
        assert!(2 * asked < 5 * objects, "{asked} of {objects}");
        let store = repo.load(Verify::Now).unwrap();
        assert_eq!(verify_history(&store, tip, 1_000), Ok(COMMITS as usize + 1));
    }
}
