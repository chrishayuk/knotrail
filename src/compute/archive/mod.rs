//! Saved sessions and a bounded result cache in SQLite.
//!
//! Evidence and the graph revision define a session. Saved results only make
//! it faster to continue: each is found by its cause, so losing any or all of
//! them changes how much runs and nothing else.
mod cache;
mod contract;
mod layout;
mod sql;
mod written;

use super::{
    budget::Budget,
    evidence::Evidence,
    memo::{Recall, Recalled},
    progress::{ArchiveId, Saved, SavedIn},
    timeline::{Held, Kept},
    Evolution, Evolve, Evolved, Operations, Options, Refusal, Session,
};
use crate::{
    database::{connect, create, has_table, log_ahead, patiently},
    ordered2::{
        place::{at, Place},
        Failure, Graph, Store,
    },
    Error, Pin,
};
use cache::Cache;
pub use contract::ExecutionContract;
use layout::Kind;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{
    collections::{BTreeMap, BTreeSet},
    error, fmt, io,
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
/// Why a saved session or evolution could not continue.
#[derive(Debug)]
#[non_exhaustive]
pub enum Unresumed<E> {
    /// The archive or the first commit could not be read.
    Archive(Failure),
    /// The budget did not allow it, or a learned graph could not be derived
    /// again.
    Refused(Refusal<E>),
}
impl<E: fmt::Display> fmt::Display for Unresumed<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(e) => write!(f, "nothing could be resumed: {e}"),
            Self::Refused(e) => write!(f, "resuming was refused: {e}"),
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for Unresumed<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Archive(e) => e.source(),
            Self::Refused(e) => e.source(),
        }
    }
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
    /// Names how values are written. Change it whenever [`decode`](Codec::decode)
    /// would read bytes of the earlier codec as something else. A codec that
    /// still reads them rightly keeps its version.
    ///
    /// Saved results of another version are not used. Saved evidence does not
    /// say yet which codec wrote it.
    fn version(&self) -> Pin;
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
    place: Place,
    codec: C,
    capacity: u64,
    /// The most bytes that a save may write.
    most: u64,
    written: Mutex<Written>,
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
    ///
    /// A file that holds anything else is refused as
    /// [`io::ErrorKind::Unsupported`] and keeps its content. SQLite may move a
    /// log that a stopped process left into it. So is an archive from before
    /// v0.4.2. A file that is there but empty is taken. A file that is not there is created, so a mistyped
    /// path gives an archive in which nothing is saved.
    pub fn open(file: &Path, codec: C, capacity: u64) -> Result<Self, Failure> {
        let mut db = connect(file, OpenFlags::SQLITE_OPEN_CREATE)?;
        db.execute_batch(sql::FLUSH_DEVICE)?;
        create(&mut db, sql::SCHEMA)?;
        if !patiently(|| has_table(&db, sql::SIZE))? {
            let what = match patiently(|| has_table(&db, sql::SESSIONS))? {
                true => "an archive from before v0.4.2, to be saved again with v0.7.7",
                false => "not an archive",
            };
            return Err(at(io::ErrorKind::Unsupported, what, file).into());
        }
        log_ahead(&db)?;
        db.execute_batch(sql::CACHE)?;
        Ok(Self {
            id: ArchiveId::default(),
            place: Place::of(&db)?,
            db: Mutex::new(db),
            codec,
            capacity,
            most: u64::MAX,
            written: Mutex::default(),
            damaged: Mutex::default(),
            rejected: AtomicU64::new(0),
        })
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
    /// missing. Use [`Archive::save_evolution`]. A probe is refused too, because
    /// nothing of it may remain.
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
    ///
    /// A probe is refused, because nothing of it may remain.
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
        if session.state().is_probe() {
            return Err(Error::Unsupported.into());
        }
        let evidence = &session.state().evidence;
        let mut progress = session.state().progress.lock();
        let mut db = lock(&self.db);
        self.place.check()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let head: Option<Pin> = tx.query_row(sql::HEAD, [name], |r| r.get(0)).optional()?;
        let last = progress.as_ref();
        let last = last.filter(|s| s.is_in(&self.id, name) && head == Some(s.head));
        // Written in full again if ticks were lost or added there, which only
        // somebody else can have done.
        let version: i64 = tx.query_row(sql::VERSION, [], |r| r.get(0))?;
        let last = match last {
            Some(last) if last.version == version => Some(last),
            Some(last) => {
                let expected = params![name, last.ticks as i64];
                let is_complete: bool = tx.query_row(sql::HAS_TICKS, expected, |r| r.get(0))?;
                is_complete.then_some(last)
            }
            None => None,
        };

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

        let mut cache = Cache::new(&tx, &self.codec, self.capacity)?;
        let lost = cache.lost()?;
        let damaged = lock(&self.damaged).clone();
        damaged.iter().try_for_each(|cause| cache.drop(cause))?;
        let results = &session.state().results;
        let find = |cause: &Pin| results.find(cause);
        // Whatever somebody else dropped since then may be a result that holds
        // here, so all of them are looked at.
        let last = last.filter(|last| last.lost == lost);
        let is_next = last.is_some();
        let (left, filled) = match last {
            Some(last) => {
                // First, because what holds again is marked as used below.
                cache.replaced(&last.replaced)?;
                cache.found(&last.found, &last.unmarked)?;
                let mut left = cache.add(&mut quota, last.fresh.iter().filter_map(find))?;
                left.extend(&damaged);
                let waiting = left.iter().chain(&last.waiting);
                let filled = cache.fill(&mut quota, waiting, find)?;
                (left, filled)
            }
            None => {
                cache.replaced(session.superseded().map(|kept| &kept.cause))?;
                let left = cache.add(&mut quota, results.iter())?;
                let filled = cache.fill(&mut quota, &left, find)?;
                cache.keep_replaced(&mut quota, session.superseded())?;
                (left, filled)
            }
        };
        let (lost, now, is_marked) = (cache.lost()?, cache.now(), cache.is_marked());
        tx.commit()?;
        self.place.check()?;
        *lock(&self.written) = quota.written;
        lock(&self.damaged).retain(|cause| !damaged.contains(cause));
        // Changed in place, since far more can wait than this save looked at.
        let before = progress.take().filter(|_| is_next);
        let (mut waiting, mut unmarked) = (BTreeSet::new(), BTreeMap::new());
        if let Some(before) = before {
            waiting = before.waiting;
            if !is_marked {
                unmarked = before.unmarked;
                unmarked.extend(before.found.into_keys().map(|cause| (cause, now)));
            }
        }
        waiting.extend(left);
        filled.settled.iter().for_each(|cause| {
            waiting.remove(cause);
        });
        waiting.extend(filled.waiting);
        *progress = Some(Saved {
            archive: self.id.clone(),
            name: name.into(),
            head,
            ticks: evidence.ticks(),
            version,
            lost,
            chain,
            fresh: BTreeSet::new(),
            found: BTreeMap::new(),
            unmarked,
            waiting,
            replaced: BTreeSet::new(),
        });
        Ok(())
    }
    /// Continue a saved session from the graph revision it followed, or None
    /// if there is no session of that name. A saved evolution is refused.
    ///
    /// Nothing is computed yet, whatever [`Options::evaluation`] says. That
    /// applies from the first change on, and [`Session::settle`] brings
    /// everything up to date. Saved results are read as evaluation needs them.
    /// The rest runs again.
    ///
    /// Resuming is the first call that [`Options::budget`] bounds, as with
    /// [`Session::new`]. [`Budget::stop`] is also asked before each saved tick
    /// is read. The archive stays as it was if this is refused.
    pub fn resume<O>(
        self: &Arc<Self>,
        name: &str,
        ops: O,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Option<Session<O>>, Unresumed<O::Error>>
    where
        O: Operations<Value = C::Value>,
        C: 'static,
    {
        let found = self.find_session(name, &layout::SESSION, ops, store, options)?;
        if let Some(session) = &found {
            let graph = Graph::open(store, session.revision())?;
            for id in session.state().evidence.occurrences() {
                Refusal::unless(graph.get(id), Refusal::Stranded(id))
                    .map_err(Unresumed::Refused)?;
            }
        }
        Ok(found)
    }
    /// Continue a saved evolution from its first commit, or None if nothing
    /// has that name. A saved session is refused.
    ///
    /// This derives every learned graph again, so it reads the results of
    /// editors or runs them. Other results wait until they are needed, as with
    /// [`Archive::resume`]. Creating the session and deriving the graphs again
    /// count together as the first call that [`Options::budget`] bounds. A
    /// refused one leaves the archive as it was.
    pub fn resume_evolution<O>(
        self: &Arc<Self>,
        name: &str,
        ops: O,
        store: &mut Store<'_>,
        options: Options,
    ) -> Resumed<O>
    where
        O: Evolve<Value = C::Value>,
        C: 'static,
    {
        let Some(session) = self.find_session(name, &layout::EVOLUTION, ops, store, options)?
        else {
            return Ok(None);
        };
        let resumed = Evolution::resume(session, store).map_err(Unresumed::Refused)?;
        Ok(Some(resumed))
    }
    fn find_session<O>(
        self: &Arc<Self>,
        name: &str,
        kind: &Kind,
        ops: O,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Option<Session<O>>, Unresumed<O::Error>>
    where
        O: Operations<Value = C::Value>,
        C: 'static,
    {
        let Some(found) = self.find_evidence(name, kind, &options.budget)? else {
            return Ok(None);
        };
        let graph = Graph::open(store, found.revision)?;
        let session = Session::resume(ops, &graph, options, found.evidence, self.clone())
            .map_err(Unresumed::Refused)?;
        *session.state().progress.lock() = found.saved;
        Ok(Some(session))
    }
    fn find_evidence<E>(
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
        kind.check(name, &bytes, id)?;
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
            version: tx.query_row(sql::VERSION, [], |r| r.get(0))?,
            lost: tx.query_row(sql::LOST, [], |r| r.get(0))?,
            chain,
            fresh: BTreeSet::new(),
            found: BTreeMap::new(),
            unmarked: BTreeMap::new(),
            waiting: BTreeSet::new(),
            replaced: BTreeSet::new(),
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
    fn find(&self, cause: &Pin) -> Result<Option<Recalled<C::Value>>, Failure> {
        type Found = (Pin, Pin, Vec<u8>, i64);
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
        let found = lock(&self.db)
            .prepare_cached(sql::RESULT)?
            .query_row([cause], row)
            .optional()?;
        let Some((id, identity, bytes, used)): Option<Found> = found else {
            return Ok(None);
        };
        let is_intact = layout::result(&self.codec, cause, &identity, &bytes) == id;
        let value = is_intact.then(|| self.codec.decode(&bytes)).flatten();
        let value = Arc::new(value.ok_or(Error::Invalid)?);
        let kept = Kept {
            cause: *cause,
            held: Held::Value { identity, value },
            seen: None,
        };
        let place = SavedIn {
            archive: self.id.clone(),
            bytes: bytes.len() as u64,
        };
        Ok(Some(Recalled {
            kept,
            saved_in: (used > cache::REPLACED).then_some(place),
        }))
    }
}
impl<C: Codec> Recall<C::Value> for Archive<C> {
    fn recall(&self, cause: &Pin) -> Option<Recalled<C::Value>> {
        self.find(cause).unwrap_or_else(|_| {
            self.rejected.fetch_add(1, Ordering::Relaxed);
            lock(&self.damaged).insert(*cause);
            None
        })
    }
}
