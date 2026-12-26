//! Saved sessions and a bounded result cache in SQLite.
//!
//! Evidence and the graph revision define a session. Saved results only make
//! it faster to continue: each is found by its cause, so losing any or all of
//! them changes how much runs and nothing else.
mod layout;
mod sql;
mod written;

use super::{
    budget::Budget,
    evidence::Evidence,
    memo::Recall,
    progress::{ArchiveId, Saved},
    timeline::{Held, Kept},
    Evolution, Evolve, Evolved, Limits, Operations, Refusal, Session,
};
use crate::{
    ordered2::{Failure, Graph, Store},
    snapshot::{Error, Pin},
};
use layout::{digest, Kind, Layout};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};
use written::Quota;
pub use written::Written;

/// An evolution and what deriving it again took, or None if none was saved.
pub type Resumed<O> = Result<Option<(Evolution<O>, Evolved)>, Unresumed<<O as Operations>::Error>>;
/// Why a saved evolution could not continue.
#[derive(Debug)]
pub enum Unresumed<E> {
    /// The archive or the first commit could not be read.
    Archive(Failure),
    /// A learned graph could not be derived again.
    Refused(Refusal<E>),
}
impl<E, F: Into<Failure>> From<F> for Unresumed<E> {
    fn from(e: F) -> Self {
        Self::Archive(e.into())
    }
}
/// What a name stands for.
struct Found<V> {
    /// The first commit.
    revision: Pin,
    /// Everything supplied since.
    evidence: Evidence<V>,
    /// What later saves can build on, unless an older version saved it.
    saved: Option<Saved>,
}

/// Converts a consumer's values to and from bytes.
pub trait Codec: Send + Sync {
    /// The same type as [`Operations::Value`].
    type Value;
    /// Every bit that [`Operations::identity`] covers.
    fn encode(&self, value: &Self::Value) -> Vec<u8>;
    /// None for bytes this codec does not understand.
    fn decode(&self, bytes: &[u8]) -> Option<Self::Value>;
}
/// Experimental store for sessions and their results, in a private file.
///
/// Digests catch accidental damage. They do not protect against someone who
/// can write to the file.
pub struct Archive<C> {
    id: ArchiveId,
    db: Mutex<Connection>,
    codec: C,
    capacity: u64,
    /// The most bytes that a save may write.
    most: u64,
    written: Mutex<Written>,
    /// For deriving the graphs of an evolution again.
    budget: Budget,
    /// Results found damaged, to be replaced by the next save.
    damaged: Mutex<BTreeSet<Pin>>,
    rejected: AtomicU64,
}
/// Every write is a transaction, so a panic elsewhere leaves nothing torn.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
impl<C: Codec> Archive<C> {
    /// Create or open an archive that keeps at most this many bytes of
    /// encoded results. Evidence is kept in full and does not count.
    pub fn open(file: &Path, codec: C, capacity: u64) -> Result<Self, Failure> {
        let mut db = Connection::open(file)?;
        db.execute_batch(sql::PRAGMAS)?;
        if db.query_row(sql::IS_READY, [], |r| r.get::<_, i64>(0))? == 0 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(sql::SCHEMA)?;
            tx.commit()?;
        }
        Ok(Self {
            id: ArchiveId::default(),
            db: Mutex::new(db),
            codec,
            capacity,
            most: u64::MAX,
            written: Mutex::default(),
            budget: Budget::UNLIMITED,
            damaged: Mutex::default(),
            rejected: AtomicU64::new(0),
        })
    }
    /// Bound what each [`Archive::resume_evolution`] may take. Without this it
    /// is unlimited. Creating the session is one call of those that the budget
    /// bounds, and deriving the graphs again another. A refused one leaves the
    /// archive as it was, and the evolution that comes back is not bounded.
    pub fn with_budget(self, budget: Budget) -> Self {
        Self { budget, ..self }
    }
    /// Refuse a save with [`Error::Limit`] before it writes more bytes than
    /// this, as [`Written::bytes`] counts them. The file then stays as it was,
    /// and the same save can be tried again.
    pub fn with_most_written(self, bytes: u64) -> Self {
        Self {
            most: bytes,
            ..self
        }
    }
    /// What the latest save that succeeded here wrote.
    pub fn written(&self) -> Written {
        *lock(&self.written)
    }
    /// Save a session under a name, replacing any earlier one. Results shared
    /// with other sessions are stored once.
    ///
    /// The graph is not included. Publish its commit first, because resuming
    /// needs that exact revision.
    ///
    /// Saving again under the same name writes only what is new, unless
    /// somebody else saved there. Replacements and withdrawals are written in
    /// full each time.
    ///
    /// The session of an evolution is refused, because its edits would be
    /// missing. Use [`Archive::save_evolution`].
    pub fn save<O>(&self, name: &str, session: &Session<O>) -> Result<(), Failure>
    where
        O: Operations<Value = C::Value>,
    {
        if session.is_driven() {
            return Err(Error::Unsupported.into());
        }
        self.store(name, &layout::SESSION, session)
    }
    /// Save an evolution under a name, replacing any session or evolution
    /// saved there.
    ///
    /// Only its first commit must be published. The learned graphs are derived
    /// again from the evidence.
    pub fn save_evolution<O>(&self, name: &str, evolution: &Evolution<O>) -> Result<(), Failure>
    where
        O: Evolve<Value = C::Value>,
    {
        self.store(name, &layout::EVOLUTION, evolution.session())
    }
    fn store<O>(&self, name: &str, kind: &Kind, session: &Session<O>) -> Result<(), Failure>
    where
        O: Operations<Value = C::Value>,
    {
        let evidence = &session.state().evidence;
        let mut progress = session.state().progress.lock();
        let mut db = lock(&self.db);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let head: Option<Pin> = tx.query_row(sql::HEAD, [name], |r| r.get(0)).optional()?;
        let last = progress.as_ref();
        let last = last.filter(|s| s.is_in(&self.id, name) && head == Some(s.head));
        // Written in full again if ticks were lost or added there.
        let last = match last {
            Some(last) => {
                let expected = params![name, last.ticks as i64];
                let is_complete: bool = tx.query_row(sql::HAS_TICKS, expected, |r| r.get(0))?;
                is_complete.then_some(last)
            }
            None => None,
        };
        let lost: i64 = tx.query_row(sql::LOST, [], |r| r.get(0))?;

        let mut quota = Quota::new(self.most);
        let (first, mut chain) = last.map_or((0, layout::START), |s| (s.ticks, s.chain));
        if last.is_none() {
            tx.execute(sql::DROP_TICKS, [name])?;
        }
        {
            let mut add = tx.prepare(sql::ADD_TICK)?;
            for (tick, observations) in (first..).zip(&evidence.observations[first as usize..]) {
                let bytes = layout::tick(&self.codec, observations);
                chain = layout::chain(&chain, &bytes);
                quota.tick(&bytes)?;
                add.execute(params![name, tick as i64, bytes])?;
            }
        }
        let bytes = layout::head(&self.codec, session.pin(0)?, chain, evidence);
        let head = kind.head(name, &bytes);
        quota.head(&bytes)?;
        tx.execute(sql::SAVE_SESSION, params![name, head, bytes])?;

        let damaged = lock(&self.damaged).clone();
        for cause in &damaged {
            tx.execute(sql::DROP, [cause])?;
        }
        let used: i64 = tx.query_row(sql::NEXT_USE, [], |r| r.get(0))?;
        // Whatever the file lost since then may be a result that holds here.
        match last.filter(|last| last.lost == lost) {
            Some(last) => {
                let results = &session.state().results;
                // What came and went since then would only be a guess at what
                // may be needed again, so it is left out.
                let causes = last.fresh.union(&damaged);
                self.put(
                    &tx,
                    &mut quota,
                    used,
                    causes.filter_map(|cause| results.find(cause)),
                )?;
            }
            None => self.put_all(&tx, &mut quota, used, session)?,
        }
        let capacity = i64::try_from(self.capacity).unwrap_or(i64::MAX);
        if tx.query_row(sql::HELD, [], |r| r.get::<_, i64>(0))? > capacity {
            self.put_all(&tx, &mut quota, used, session)?;
            tx.execute(sql::EVICT, [capacity])?;
        }
        tx.commit()?;
        *lock(&self.written) = quota.written;
        lock(&self.damaged).retain(|cause| !damaged.contains(cause));
        *progress = Some(Saved {
            archive: self.id.clone(),
            name: name.into(),
            head,
            ticks: evidence.ticks(),
            lost,
            chain,
            fresh: BTreeSet::new(),
        });
        Ok(())
    }
    /// Results that hold rank above superseded ones, so that those go first.
    fn put_all<O>(
        &self,
        tx: &Transaction<'_>,
        quota: &mut Quota,
        used: i64,
        session: &Session<O>,
    ) -> Result<(), Failure>
    where
        O: Operations<Value = C::Value>,
    {
        self.put(tx, quota, used, session.superseded())?;
        self.put(tx, quota, used + 1, session.state().results.iter())
    }
    /// Add results, or note that they are in use.
    fn put<'k>(
        &self,
        tx: &Transaction<'_>,
        quota: &mut Quota,
        used: i64,
        results: impl Iterator<Item = &'k Kept<C::Value>>,
    ) -> Result<(), Failure>
    where
        C::Value: 'k,
    {
        let mut touch = tx.prepare(sql::TOUCH)?;
        let mut add = tx.prepare(sql::ADD)?;
        for kept in results {
            // What an operation waits for is found out again for free.
            let Held::Value { identity, value } = &kept.held else {
                continue;
            };
            if touch.execute(params![kept.cause, used])? == 0 {
                let value = self.codec.encode(value);
                quota.result(&value)?;
                let id = digest(layout::RESULT, [&kept.cause, identity, &value]);
                add.execute(params![kept.cause, id, identity, used, value])?;
            }
        }
        Ok(())
    }
    /// Continue a saved session from the graph revision it followed, or None
    /// if there is no session of that name. A saved evolution is refused.
    ///
    /// It starts [`super::Evaluation::OnDemand`] with nothing computed. Saved
    /// results are read as evaluation needs them. The rest runs again.
    pub fn resume<O>(
        self: &Arc<Self>,
        name: &str,
        ops: O,
        store: &Store<'_>,
        limits: Limits,
    ) -> Result<Option<Session<O>>, Failure>
    where
        O: Operations<Value = C::Value>,
        C: 'static,
    {
        let resumed = self.resume_within(name, ops, store, limits, Budget::UNLIMITED);
        resumed.map_err(|unresumed| match unresumed {
            Unresumed::Archive(failure) => failure,
            Unresumed::Refused(Refusal::Graph(error)) => error.into(),
            // Only a budget refuses in any other way.
            Unresumed::Refused(_) => Error::Limit.into(),
        })
    }
    /// Like [`Archive::resume`], under a budget from the start.
    /// [`Budget::stop`] is asked before each saved tick is read, and the rest is
    /// as with [`Session::within`]. The archive stays as it was if this is
    /// refused.
    pub fn resume_within<O>(
        self: &Arc<Self>,
        name: &str,
        ops: O,
        store: &Store<'_>,
        limits: Limits,
        budget: Budget,
    ) -> Result<Option<Session<O>>, Unresumed<O::Error>>
    where
        O: Operations<Value = C::Value>,
        C: 'static,
    {
        let Some(found) = self.find_session(name, &layout::SESSION, &budget)? else {
            return Ok(None);
        };
        let graph = Graph::open(store, found.revision)?;
        for id in found.evidence.occurrences() {
            graph.get(id)?;
        }
        let (evidence, archive) = (found.evidence, self.clone());
        let session = Session::resume(ops, &graph, limits, evidence, archive, budget)
            .map_err(Unresumed::Refused)?;
        *session.state().progress.lock() = found.saved;
        Ok(Some(session))
    }
    /// Continue a saved evolution from its first commit, or None if nothing
    /// has that name. A saved session is refused.
    ///
    /// This derives every learned graph again, so it reads the results of
    /// editors or runs them. Other results wait until they are needed.
    pub fn resume_evolution<O>(
        self: &Arc<Self>,
        name: &str,
        ops: O,
        store: &mut Store<'_>,
        limits: Limits,
    ) -> Resumed<O>
    where
        O: Evolve<Value = C::Value>,
        C: 'static,
    {
        let budget = self.budget.clone();
        let Some(found) = self.find_session(name, &layout::EVOLUTION, &budget)? else {
            return Ok(None);
        };
        let graph = Graph::open(store, found.revision)?;
        let (evidence, archive) = (found.evidence, self.clone());
        let session = Session::resume(ops, &graph, limits, evidence, archive, budget)
            .map_err(Unresumed::Refused)?;
        *session.state().progress.lock() = found.saved;
        let mut resumed = Evolution::resume(session, store).map_err(Unresumed::Refused)?;
        resumed.0.set_budget(Budget::UNLIMITED);
        Ok(Some(resumed))
    }
    fn find_session<E>(
        &self,
        name: &str,
        kind: &Kind,
        budget: &Budget,
    ) -> Result<Option<Found<C::Value>>, Unresumed<E>> {
        let mut db = lock(&self.db);
        // One transaction, so that the ticks belong to the head.
        let tx = db.transaction()?;
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        let found = tx.query_row(sql::SESSION, [name], row).optional()?;
        let Some((id, bytes)): Option<(Pin, Vec<u8>)> = found else {
            return Ok(None);
        };
        let whole = |has_withdrawn| {
            let (revision, evidence) = layout::read_whole(&self.codec, &bytes, has_withdrawn)?;
            Ok(Some(Found {
                revision,
                evidence,
                saved: None,
            }))
        };
        match kind.layout(name, &bytes, id).ok_or(Error::Invalid)? {
            Layout::Whole => return whole(false),
            Layout::Withdrawn => return whole(true),
            Layout::Ticks => {}
        }
        let mut head = layout::read_head(&self.codec, &bytes)?;
        let mut chain = layout::START;
        let mut ticks = tx.prepare(sql::TICKS)?;
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        for tick in ticks.query_map([name], row)? {
            if budget.stop.as_ref().is_some_and(|stop| stop()) {
                return Err(Unresumed::Refused(Refusal::Stopped));
            }
            let (number, tick): (i64, Vec<u8>) = tick?;
            // Later ticks go behind this one, so it must be where it belongs.
            if number != head.evidence.ticks() as i64 {
                return Err(Error::Invalid.into());
            }
            chain = layout::chain(&chain, &tick);
            let observations = layout::read_tick(&self.codec, &tick)?;
            head.evidence.observations.push(observations);
        }
        if (head.evidence.ticks(), chain) != (head.ticks, head.chain) {
            return Err(Error::Invalid.into());
        }
        let saved = Saved {
            archive: self.id.clone(),
            name: name.into(),
            head: id,
            ticks: head.ticks,
            lost: tx.query_row(sql::LOST, [], |r| r.get(0))?,
            chain,
            fresh: BTreeSet::new(),
        };
        Ok(Some(Found {
            revision: head.revision,
            evidence: head.evidence,
            saved: Some(saved),
        }))
    }
    /// Encoded bytes of results held.
    pub fn held(&self) -> Result<u64, Failure> {
        let held: i64 = lock(&self.db).query_row(sql::HELD, [], |r| r.get(0))?;
        Ok(held as u64)
    }
    /// Lookups that found something unusable, or failed. Each was treated as
    /// a missing result.
    pub fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }
    fn find(&self, cause: &Pin) -> Result<Option<Kept<C::Value>>, Failure> {
        type Found = (Pin, Pin, Vec<u8>);
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
        let found = lock(&self.db)
            .prepare_cached(sql::RESULT)?
            .query_row([cause], row)
            .optional()?;
        let Some((id, identity, bytes)): Option<Found> = found else {
            return Ok(None);
        };
        let is_intact = digest(layout::RESULT, [cause, &identity, &bytes]) == id;
        let value = is_intact.then(|| self.codec.decode(&bytes)).flatten();
        let value = Arc::new(value.ok_or(Error::Invalid)?);
        Ok(Some(Kept {
            cause: *cause,
            held: Held::Value { identity, value },
            seen: None,
        }))
    }
}
impl<C: Codec> Recall<C::Value> for Archive<C> {
    fn recall(&self, cause: &Pin) -> Option<Kept<C::Value>> {
        self.find(cause).unwrap_or_else(|_| {
            self.rejected.fetch_add(1, Ordering::Relaxed);
            lock(&self.damaged).insert(*cause);
            None
        })
    }
}
