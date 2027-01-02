//! Sessions saved in the repository that holds their graphs.
//!
//! A save is one transaction: what the session was told, the commits that it
//! learned, a branch that moves with it, and its results. Results only make it
//! faster to go on. Each has a digest, so a damaged one is computed again.
//! `docs/session-format.md` describes the tables.
#[cfg(test)]
mod again;
#[cfg(test)]
mod alone;
mod based;
mod corrected;
#[cfg(test)]
mod meanwhile;
mod open;
mod refused;
mod reread;

pub use corrected::{Corrected, Origin, Uncorrected};
pub use refused::Unopened;
use reread::Reader;

use super::{
    bases::Looked,
    evidence::{Filed, Filing, Reread},
    log::tables::{
        self, Failed, Gate, Heard, Ledger, Limit, Listener, Parents, Put, SessionRow, Start,
    },
    memo::{Recall, Recalled},
    unwind::concluded,
    Checkpoint, Codec, Evolution, Evolve, Index, Log, Operations, Session, Subject, Unread,
};
use crate::{
    ordered2::{seen::Seen, sessions, Commit, Failure, Repository},
    Error, Pin,
};
use rusqlite::Transaction;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};

/// What one save added, without what the database needs to keep it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changed {
    /// Entries of the log.
    pub entries: u64,
    /// Rows that say which result holds where.
    pub rows: u64,
    /// Results that were not there yet.
    pub results: u64,
    /// Bytes of all of these, and of the row of the session. The commits are not
    /// among them.
    pub bytes: u64,
}
/// Saves sessions into a [`Repository`] and opens them again.
///
/// **A save is as durable as the repository was opened.** With
/// [`Durability::System`](crate::ordered2::Durability::System), a loss of power on
/// macOS can undo a save that was acknowledged. Whoever comes from `Archive`, which
/// always asked the device to empty its cache, takes
/// [`Durability::Device`](crate::ordered2::Durability::Device).
///
/// Digests catch accidental damage. They do not protect against someone who
/// can write to the file.
pub struct Sessions<C> {
    /// The copy of the repository that this belongs to.
    copy: Pin,
    /// Finds results by cause while the caller writes. None for a repository in
    /// memory, which has no second connection.
    reader: Option<Arc<Mutex<Listener>>>,
    codec: Arc<C>,
    /// The most bytes of everything derived, for all sessions together.
    capacity: u64,
    /// The most bytes that a save may write.
    most: u64,
    changed: Mutex<Changed>,
    rejected: AtomicU64,
    /// What a test does while a save begins once more.
    #[cfg(test)]
    during: Mutex<Option<again::During>>,
}
/// What the session has to be told once a save is certain.
type Stored<V> = (super::Saved, Option<Filing<V>>);
/// Every write is a transaction, so a panic elsewhere leaves nothing torn.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
impl<C: Codec + 'static> Sessions<C> {
    /// Save sessions in this repository, and let their results take at most this
    /// many bytes. That covers the rows that say where each holds. What a session
    /// was told is kept in full and does not count.
    ///
    /// **This limit also decides what opening costs,** in time and in memory. Opening
    /// reads and holds every saved result that the limit let stay, so without a limit
    /// it grows with the history. Results that were dropped are computed again when a
    /// correction reaches them, so a small limit costs work there. It never changes an
    /// answer.
    ///
    /// Computing what was dropped is no logical work of a call. [`Spent::restoring`]
    /// says how much it was, and [`Options::restoring`] bounds it, which has no bound
    /// by default. So a call after opening is refused at the same logical point as
    /// without a stop, whatever this limit is, if nothing was in doubt at the save.
    ///
    /// [`Spent::restoring`]: crate::compute::Spent::restoring
    /// [`Options::restoring`]: crate::compute::Options::restoring
    ///
    /// The first call makes the tables. From then on a version of Knotrail that
    /// does not know them can read the repository but not write to it.
    pub fn of(repository: &mut Repository, codec: C, capacity: u64) -> Result<Self, Failure> {
        let is_new = !repository.read(|tx| sessions::are_kept(tx))?;
        if is_new {
            repository.transact(|tx| {
                // Somebody else may have been faster.
                if !sessions::are_kept(tx)? {
                    tables::create(tx).map_err(|failed| match failed {
                        Failed::Store(failure) => failure,
                        _ => Error::Invalid.into(),
                    })?;
                }
                Ok(())
            })?;
        }
        Ok(Self {
            copy: repository.copy(),
            reader: repository
                .reader()?
                .map(|db| Arc::new(Mutex::new(Listener::new(db)))),
            codec: Arc::new(codec),
            capacity,
            most: u64::MAX,
            changed: Mutex::default(),
            rejected: AtomicU64::new(0),
            #[cfg(test)]
            during: Mutex::default(),
        })
    }
    /// Refuse a save with [`Error::Limit`] if it would write more bytes than
    /// this, as [`Changed::bytes`] counts them. The file then stays as it was,
    /// and the same save can be tried again.
    pub fn with_most_written(self, bytes: u64) -> Self {
        Self {
            most: bytes,
            ..self
        }
    }
    /// What the latest save that succeeded here wrote.
    pub fn written(&self) -> Changed {
        *lock(&self.changed)
    }
    /// Results that were found damaged and not used. Each is computed again when
    /// it is needed. One that is missing is not counted, and neither is one that
    /// could not be read.
    pub fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }
    /// Bytes of everything derived, for all sessions.
    pub fn held(&self, repository: &Repository) -> Result<u64, Failed> {
        self.belongs(repository)?;
        let held = repository.read(tables::held);
        held.map_err(|failed| self.explain(repository, failed))
    }
    /// Drop every result and all that says where one holds, for all sessions. No
    /// answer changes, and whoever saves next writes what it knows again.
    ///
    /// This is the repair for derived data that
    /// [`audit`](crate::compute::tables::audit) refuses. A save does it by itself if the
    /// damage is in its way. If something was found to be wrong before and the count of the
    /// results is lost or does not match them any more, the save is refused as
    /// [`Failed::Suspect`] instead, and only this call drops them. Damage that no save
    /// meets stays until this is called, and costs time only.
    ///
    /// **It is also for whoever does not trust the saved results.** A running session that took
    /// one of them, here or in another process, gives up the results that it holds with its
    /// next save and computes them again. What was observed, the log and the checkpoints stay.
    /// So this costs computing also if it is only called to save space. A session that computed
    /// all of them itself keeps them. v0.10.1 and earlier do not notice, and a session that
    /// runs there has to be opened again.
    ///
    /// **This does not undo what was learned from a wrong result.** The graphs of an evolution
    /// stay, nothing says that they are wrong, and it is not in doubt. For one that learns, this
    /// is one step of several. After it come verifying every checkpoint, a new one that is verified too, and
    /// [learning again](super::Evolution::learn_again) if one is found to be wrong. The section
    /// "If you do not trust the saved results" of `docs/compute.md` has all the calls.
    ///
    /// SQLite checks the whole file before and after. If anything else in it is damaged,
    /// this is refused as [`Failed::File`] and changes nothing.
    pub fn forget_results(&self, repository: &mut Repository) -> Result<(), Failed> {
        self.belongs(repository)?;
        let done = repository.save_with(&[], (&[], Failed::Unpublished), (None, None), |tx| {
            tables::guarded(tx, Start::Forget, |_| Ok(()))
        });
        done.map_err(|failed| self.explain(repository, failed))
    }
    /// Keep an index, and open the session of this name with it from now on, so that
    /// opening asks nobody about every occurrence.
    ///
    /// It has to describe the commit of the first tick, or the one that the session
    /// follows if there is no tick yet, and to be made from a store that was loaded
    /// from here. Opening does without one that is lost or describes something
    /// else, unless [`Options::needs_index`](super::Options::needs_index) is set. An
    /// index that the options name comes first.
    pub fn save_index(
        &self,
        repository: &mut Repository,
        name: &str,
        index: &Index,
    ) -> Result<(), Failed> {
        self.belongs(repository)?;
        let lineage = repository.lineage();
        let kept = repository.keep_with((index.pin(), index.segment()), |tx| {
            tables::set_index(tx, &lineage, name, index.pin())
        });
        kept.map_err(|failed| self.explain(repository, failed))
    }
    /// What the latest save under a name wrote, among it the number of entries and
    /// the digest of the last one. None if there is no such session. This reads the
    /// row of the session and the two ends of its log.
    pub fn look(&self, repository: &Repository, name: &str) -> Result<Option<SessionRow>, Failed> {
        self.belongs(repository)?;
        let row = repository.read(|tx| tables::look(tx, &repository.lineage(), name));
        row.map_err(|failed| self.explain(repository, failed))
    }
    fn belongs(&self, repository: &Repository) -> Result<(), Error> {
        match repository.copy() == self.copy {
            true => Ok(()),
            false => Err(Error::Unsupported),
        }
    }
    /// Save a session under a name. Saving again writes only what is new.
    ///
    /// Every commit that it followed since the last save has to be in the repository,
    /// also one that it no longer follows. Otherwise this is refused as
    /// [`Failed::Unpublished`], which names it. Publish it and save again. It is refused as [`Error::Stale`] if somebody else
    /// saved under this name since, or if the name is taken by a session that this
    /// one does not go on from. After a refusal the file and the session are as
    /// they were.
    ///
    /// If damage to the saved results is in the way, this begins once more by itself, in
    /// a new transaction that reads everything again, and drops the results of all
    /// sessions if they are still damaged. No answer changes. Damage anywhere else is
    /// refused and drops nothing, as [`Failed::File`] if SQLite finds it.
    ///
    /// **The first save of a session through a [`Repository`] reads its whole log,** and so
    /// does one after another process wrote. One that goes on reads what it wrote and wrote
    /// over, and a stretch of the rest. If it finds an entry missing, out of order or
    /// damaged, the save is refused and the session in memory goes on. The document on the
    /// format says what is noticed when.
    ///
    /// **A saved session keeps its name.** Saving it under a second one is refused as
    /// [`Error::Stale`] too, although nobody else saved anything: there is no log
    /// under that name that this session could go on from. The same holds for an
    /// evolution. To have another one, begin it anew and tell it the same.
    ///
    /// **[`Failure::Committed`] is no refusal.** Everything was saved, and the file was
    /// moved or replaced meanwhile. Open the session again where it is now. This one
    /// cannot be saved any more.
    ///
    /// Nothing of a probe can be saved. For the session of an evolution use
    /// [`Sessions::save_evolution`].
    pub fn save<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        session: &mut Session<O>,
    ) -> Result<(), Failed>
    where
        O: Operations<Value = C::Value>,
    {
        self.save_on(repository, name, None, session)
    }
    /// The same, and move a branch to the commit that the session follows, or make
    /// the branch there. Both happen or neither.
    ///
    /// The commit has to descend from the tip of the branch. Otherwise this is
    /// refused as [`Error::Stale`].
    pub fn save_on<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        branch: Option<&str>,
        session: &mut Session<O>,
    ) -> Result<(), Failed>
    where
        O: Operations<Value = C::Value>,
    {
        if session.subject() == Subject::Evolution {
            return Err(Error::Unsupported.into());
        }
        let (saved, filed) = self.store(repository, name, branch, session, (&[], &[]), None)?;
        session.hand_over(saved)?;
        session.file(filed);
        Ok(())
    }
    /// Save an evolution with every commit that it learned and still names. See
    /// [`Sessions::save`].
    ///
    /// If everything was [learned again](Evolution::learn_again), this completes it or says
    /// why it does not, as [`Failed::Refuted`] if nothing was written and as
    /// [`Failed::Superseded`] if the rest was saved.
    pub fn save_evolution<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        evolution: &mut Evolution<O>,
    ) -> Result<(), Failed>
    where
        O: Evolve<Value = C::Value>,
    {
        self.save_evolution_on(repository, name, None, evolution)
    }
    /// The same, and move a branch to the commit for the next tick, as with
    /// [`Sessions::save_on`]. After a change to the past the learned commits no
    /// longer descend from those before, so they need a branch of their own.
    pub fn save_evolution_on<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        branch: Option<&str>,
        evolution: &mut Evolution<O>,
    ) -> Result<(), Failed>
    where
        O: Evolve<Value = C::Value>,
    {
        let is_learned = evolution.is_learned();
        if evolution.is_ready() {
            // The old history is saved first, so that a branch can keep it.
            let session = evolution.session();
            if session.unsaved() > 0 || session.last_save().is_none() {
                self.write_evolution(repository, name, None, evolution, None)?;
            }
        }
        if !evolution.start_completing() {
            self.write_evolution(repository, name, branch, evolution, None)?;
            if is_learned {
                // The caller expects that this completed it.
                evolution.give_up_learned();
                return Err(Failed::Superseded);
            }
            return Ok(());
        }
        let write =
            |evolution: &mut _| self.write_evolution(repository, name, branch, evolution, None);
        let done = concluded(evolution, write, Evolution::end_completing);
        if matches!(done, Err(Failed::Refuted)) {
            // What was learned again does not count. The next call begins once more.
            let refuted = repository.read(|tx| tables::refutations(tx))?;
            evolution.session_mut().questioned_by(refuted);
        }
        if done.is_ok() {
            // It can have been learned again on another base, or on the wrong one.
            let looked = based::look_in(repository, evolution.session(), Limit::UNASKED);
            evolution.session_mut().found_of_base(looked);
        }
        done
    }
    /// Save a session with a [checkpoint](Session::checkpoint) that it just made.
    /// Both are kept or neither. The session goes on following the branch that it
    /// was saved on.
    ///
    /// Refused as [`Error::Missing`] if no entry of its log names the checkpoint, and
    /// otherwise as [`Sessions::save`] is. Nobody goes on from it before a
    /// [receipt](Session::admit) is saved. To verify it, take the
    /// [log](Sessions::log).
    pub fn save_checkpoint<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        session: &mut Session<O>,
        checkpoint: &Checkpoint,
    ) -> Result<(), Failed>
    where
        O: Operations<Value = C::Value>,
    {
        if session.subject() == Subject::Evolution {
            return Err(Error::Unsupported.into());
        }
        let (saved, filed) = self.store(
            repository,
            name,
            None,
            session,
            (&[], &[]),
            Some(checkpoint),
        )?;
        session.hand_over(saved)?;
        session.file(filed);
        Ok(())
    }
    /// The same for an evolution.
    pub fn save_evolution_checkpoint<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        evolution: &mut Evolution<O>,
        checkpoint: &Checkpoint,
    ) -> Result<(), Failed>
    where
        O: Evolve<Value = C::Value>,
    {
        self.write_evolution(repository, name, None, evolution, Some(checkpoint))
    }
    fn write_evolution<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        branch: Option<&str>,
        evolution: &mut Evolution<O>,
        checkpoint: Option<&Checkpoint>,
    ) -> Result<(), Failed>
    where
        O: Evolve<Value = C::Value>,
    {
        let (session, learned) = (
            evolution.session(),
            (evolution.learned(), evolution.mended()),
        );
        let (saved, filed) = self.store(repository, name, branch, session, learned, checkpoint)?;
        evolution.hand_over(saved)?;
        evolution.session_mut().file(filed);
        Ok(())
    }
    /// Tell a new evolution which results were found to be wrong before it began. Without
    /// this it counts as [doubtful](crate::compute::Trust::Doubtful) from its first save on,
    /// if there is one in the repository. Refused as [`Error::Unsupported`] after its first tick,
    /// and as [`Failed::Refuted`] if the file does not say any more what was found to be wrong.
    /// Then the evolution would stay in doubt here, so begin it in a new repository. A row
    /// of a session that is damaged is [`Damage::Sessions`](crate::ordered2::Damage::Sessions).
    pub fn begin_evolution<O>(
        &self,
        repository: &Repository,
        evolution: &mut Evolution<O>,
    ) -> Result<(), Failed>
    where
        O: Evolve<Value = C::Value>,
    {
        self.belongs(repository)?;
        if evolution.session().ticks() > 0 {
            return Err(Error::Unsupported.into());
        }
        let refuted = repository.read(|tx| tables::refutations_or_why(tx))?;
        evolution.session_mut().begins(refuted);
        let looked = based::look_in(repository, evolution.session(), Limit::UNASKED);
        evolution.session_mut().found_of_base(looked);
        Ok(())
    }
    /// The log of a saved session with its checkpoints, to verify one while the
    /// session goes on. None if there is none of that name.
    pub fn log(&self, repository: &Repository, name: &str) -> Result<Option<Log>, Failed> {
        self.belongs(repository)?;
        repository.read(|tx| tables::load(tx, &repository.lineage(), name))
    }
    fn store<O>(
        &self,
        repository: &mut Repository,
        name: &str,
        branch: Option<&str>,
        session: &Session<O>,
        (learned, mended): (&[Commit], &[Pin]),
        checkpoint: Option<&Checkpoint>,
    ) -> Result<Stored<C::Value>, Failed>
    where
        O: Operations<Value = C::Value>,
    {
        self.belongs(repository)?;
        if session.state().is_probe() {
            return Err(Error::Unsupported.into());
        }
        let mut named = named(session);
        // A base that is there already does not say what it builds on.
        named.extend(mended);
        let commits = needed(learned, &mut named);
        let named: Vec<Pin> = named.into_iter().collect();
        let lineage = repository.lineage();
        let head = branch.map(|branch| (branch, session.revision()));
        let old = session.completing().zip(session.state().notes.end());
        let old = old.map(|(old, (begin, entries, _))| (replaced(&begin, entries), old, true));
        let old = match corrected::branch(&lineage, name, &*self.codec, session)? {
            Some((name, base)) => Some((name, base, false)),
            None => old,
        };
        let old = old
            .as_ref()
            .map(|(name, at, is_any)| (name.as_str(), *at, *is_any));
        // What the save writes needs identities. They are worked out here, before anybody
        // else has to wait for the write.
        session.state().results.name_all(session.operations());
        let write = |gate: &Gate<'_>, seen: &Seen, is_anew| {
            // A second attempt relies on nothing that the first one did.
            let id = match is_anew {
                true => None,
                false => tables::seen(gate.tx(), seen, name),
            };
            let whose = (&lineage, name, id.is_some());
            // Nobody else wrote since, so to compare the results again would find the same.
            let established = seen.results().filter(|_| !is_anew).map(|left| left.count);
            // First of all, since the ledger can drop what it finds damaged.
            let doubt = tables::Doubt::of_save(gate.tx(), established)?;
            let mut ledger = Ledger::open_for(gate, id, seen.held())?;
            let (codec, to) = (&*self.codec, branch.map(Some));
            let mut put = tables::put((gate, doubt), whose, codec, session, to)?;
            // What it took goes if the shared results were dropped since, now or by somebody
            // else. What it computed without any of them says nothing worse than before.
            let taken = session.state().taken.get();
            let had_others = taken.is_some_and(|taken| *taken != ledger.epoch());
            put.verdict.had_others = had_others;
            put.is_shared &= !had_others;
            let known = &put.known;
            if is_anew {
                ledger.doubt(known.id)?;
            }
            let lacks = tables::derive(&mut ledger, &put, session, |ledger| match put.is_shared {
                true => tables::place(ledger, known, codec, session, self.capacity),
                // It holds results from before somebody found one to be wrong.
                false => Ok(true),
            })?;
            if let Some(checkpoint) = checkpoint {
                tables::keep_in(gate.tx(), whose, checkpoint)?;
            }
            let before = ledger.turn(known.id);
            let mut written = tables::vouch(&mut ledger, known, session, lacks)?;
            let (bytes, rows, results) = ledger.written;
            let held = ledger.close()?;
            written.is_listed = tables::list(gate.tx(), known, session, (before, written.turn))?;
            put.keep_doubt(gate.tx())?;
            let read = put.confirm(gate.tx(), id.map(|id| seen.cursor(id)))?;
            let left = put.left(gate.tx(), &read, held)?;
            let changed = Changed {
                entries: put.entries,
                rows,
                results,
                bytes: put.bytes + bytes,
            };
            if changed.bytes > self.most {
                return Err(Error::Limit.into());
            }
            put.saved.with(written, put.verdict);
            #[cfg(test)]
            self.meet(again::Moment::Written, is_anew);
            Ok(((put, changed), left))
        };
        let mut save = |start| {
            // Somebody else can have repaired it since the first attempt.
            let is_anew = start == Start::Damaged;
            let more = |tx: &Transaction<'_>, seen: &Seen| {
                tables::guarded(tx, start, |gate| write(gate, seen, is_anew))
            };
            let again =
                |tx: &Transaction<'_>, (put, _): &(Put, Changed), written| put.is_kept(tx, written);
            let named = (&named[..], Failed::Unpublished);
            repository.save_seen(&commits, named, (head, old), more, again)
        };
        // What is derived contradicts itself, and nothing was written. After damage SQLite
        // refuses every other write of a transaction, so this takes a new one. Somebody
        // else can have written meanwhile, so it takes over nothing that the first read.
        let mut done = save(Start::Healthy);
        if let Err(Failed::Derived) = done {
            #[cfg(test)]
            self.meet(again::Moment::Between, true);
            done = save(Start::Damaged);
        }
        let (put, changed) = done.map_err(|failed| self.refused(repository, failed))?;
        *lock(&self.changed) = changed;
        if let Some((left, reader)) = repository.established().zip(self.reader.as_ref()) {
            // If this fails, or somebody looks something up just now, the next lookup finds
            // out by itself. A save does not wait for that.
            if let Ok(mut reader) = reader.try_lock() {
                #[cfg(test)]
                self.meet(again::Moment::Committed, true);
                _ = reader.follow(left, || repository.established().is_some());
            }
        }
        let filed = self.filing(put.known.id, put.filed);
        Ok((put.saved, filed))
    }
    /// How a session gives up saved evidence. None if nobody could read it again.
    fn filing(&self, session: i64, ticks: Vec<(u64, Filed, usize)>) -> Option<Filing<C::Value>> {
        let source = self.source(session)?;
        Some(Filing { source, ticks })
    }
    /// Where the log of a session is read again. None if nobody could.
    fn source(&self, session: i64) -> Option<Arc<dyn Reread<C::Value>>> {
        Some(Arc::new(Reader {
            db: self.reader.clone()?,
            codec: self.codec.clone(),
            session,
        }))
    }
}
impl<C> Sessions<C> {
    /// The same as [`Self::explain`] for a save. A page that has two owners can also show as
    /// something saved that is not whole. Then the name stays, but no later write may meet
    /// the same page and not notice it.
    fn refused(&self, repository: &Repository, failed: Failed) -> Failed {
        let failed = self.explain(repository, failed);
        let is_saved = matches!(
            failed,
            Failed::Unread(Unread::Damaged { .. })
                | Failed::Session
                | Failed::Store(Failure::Damaged(_))
        );
        if is_saved {
            repository.check_once(tables::damage);
        }
        failed
    }
    /// Name the damage, if SQLite only says that there is some. If it cannot be repaired,
    /// the repository takes no write any more.
    pub(super) fn explain(&self, repository: &Repository, failed: Failed) -> Failed {
        let mut failed = Some(failed);
        let said = repository.read(|tx| {
            let said = failed.take().map(|failed| tables::explain(tx, failed));
            Ok::<_, Failed>(said)
        });
        let failed = match (said, failed) {
            (Ok(Some(failed)), _) | (_, Some(failed)) | (Err(failed), None) => failed,
            (Ok(None), None) => Failed::Derived,
        };
        if let Failed::File(said) = &failed {
            repository.give_up(said);
        }
        failed
    }
}
/// The branch that keeps the graphs of an evolution that were learned again since, by the
/// digest of the first entry of its log and the number of entries that it had by then.
fn replaced(begin: &Pin, entries: u64) -> String {
    let mut name = String::from(tables::REPLACED);
    begin.iter().for_each(|byte| _ = write!(name, "{byte:02x}"));
    _ = write!(name, "/{entries}");
    name
}
/// The learned commits that a save has to write: those that it names and all that they
/// build on. The base of a [rebase](Evolution::rebase) can be one that no tick ran on
/// since. Their parents are added to what has to be there after the save.
fn needed<'l>(learned: &'l [Commit], named: &mut BTreeSet<Pin>) -> Vec<&'l Commit> {
    let parents: BTreeMap<Pin, &[Pin]> = learned.iter().map(|c| (c.pin(), c.parents())).collect();
    let mut next: Vec<Pin> = named.iter().copied().collect();
    while let Some(pin) = next.pop() {
        let behind = parents.get(&pin).copied().unwrap_or_default();
        next.extend(behind.iter().filter(|parent| named.insert(**parent)));
    }
    // The same one can have been learned again after a correction.
    let mut seen = BTreeSet::new();
    let is_needed = |c: &&Commit| named.contains(&c.pin()) && seen.insert(c.pin());
    learned.iter().filter(is_needed).collect()
}
/// Commits that this save names and no earlier one did.
fn named<O: Operations>(session: &Session<O>) -> BTreeSet<Pin> {
    let notes = &session.state().notes;
    let mut named = BTreeSet::from_iter(notes.named());
    let (moves, saved) = (notes.moves(), notes.saved_ticks());
    let first = if moves.all.is_some() { 0 } else { saved };
    let ticks = (first..session.ticks()).chain(moves.ticks.keys().copied());
    named.extend(ticks.filter_map(|tick| session.revision_at(tick)));
    named.insert(session.revision());
    named
}
impl<C: Codec + 'static> Recall<C::Value> for Sessions<C> {
    fn look_at(&self, bases: &[Pin], parents: Parents<'_>) -> Looked {
        self.look_beside(bases, parents)
    }
    fn refuted(&self) -> Option<Pin> {
        lock(self.reader.as_ref()?).refuted().ok().flatten()
    }
    fn recall(&self, known: Option<Pin>, cause: &Pin) -> Recalled<C::Value> {
        let Some(reader) = &self.reader else {
            return Recalled::Nothing;
        };
        let codec = &*self.codec;
        let found = lock(reader).look(known, |tx| tables::recall(tx, codec, cause));
        let (found, epoch) = match found {
            Ok(Heard::Same(found, epoch)) => (found, epoch),
            Ok(Heard::Refuted) => return Recalled::Refuted,
            // What cannot be read now is as good as missing, here and below.
            Ok(Heard::Unsure) | Err(_) => return Recalled::Nothing,
        };
        let found = found.unwrap_or_else(|failure| {
            // One that could not be read now, for example because the database is
            // busy, is as good as missing. That says nothing against it.
            let is_damaged = matches!(failure, Failure::Graph(_));
            self.rejected
                .fetch_add(is_damaged.into(), Ordering::Relaxed);
            None
        });
        found.map_or(Recalled::Nothing, |kept| {
            Recalled::Found(Box::new(kept), epoch)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{commit, Body, Edit, Store};

    /// So a save does not follow the whole history: what is behind the first commit that
    /// it has no copy of is in the file with it.
    #[test]
    fn a_save_follows_what_was_learned_and_one_commit_more() {
        let (mut store, mut learned) = (Store::new(), vec![]);
        let mut chain: Vec<Pin> = vec![];
        for id in 1..=8 {
            let put = Edit::PutNode(id, Body::new("Op", id, &[]).unwrap());
            let parents = Vec::from_iter(chain.last().copied());
            let next = commit(&store, &parents, &[put]).unwrap();
            chain.push(next.clone().admit(&mut store).unwrap());
            learned.push(next);
        }
        let (saved, newest) = (5, chain[7]);
        let mut named = BTreeSet::from([newest]);
        let written = needed(&learned[saved..], &mut named);
        let written: Vec<Pin> = written.iter().map(|c| c.pin()).collect();
        assert_eq!(written, chain[saved..]);
        assert_eq!(named, chain[saved - 1..].iter().copied().collect());
    }
}
