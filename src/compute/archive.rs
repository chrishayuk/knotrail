//! Saved sessions and a bounded result cache in SQLite.
//!
//! Evidence and the graph revision define a session. Saved results only make
//! it faster to continue: each is found by its cause, so losing any or all of
//! them changes how much runs and nothing else.
use super::{
    evidence::{ByOccurrence, Evidence},
    memo::Recall,
    state::State,
    timeline::{Held, Kept},
    Evolution, Evolve, Evolved, Limits, Operations, Refusal, Session,
};
use crate::{
    ordered2::{
        wire::{Reader, Writer},
        Failure, Graph, Store,
    },
    snapshot::{Error, Pin},
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};

mod sql {
    pub const SCHEMA: &str = "PRAGMA journal_mode=WAL;
        PRAGMA synchronous=FULL;
        PRAGMA fullfsync=1;
        CREATE TABLE IF NOT EXISTS compute_session(
          name TEXT PRIMARY KEY,
          digest BLOB NOT NULL CHECK(length(digest)=32),
          evidence BLOB NOT NULL) STRICT;
        CREATE TABLE IF NOT EXISTS compute_result(
          sequence INTEGER PRIMARY KEY,
          cause BLOB NOT NULL UNIQUE CHECK(length(cause)=32),
          digest BLOB NOT NULL CHECK(length(digest)=32),
          identity BLOB NOT NULL CHECK(length(identity)=32),
          used INTEGER NOT NULL,
          value BLOB NOT NULL) STRICT;
        CREATE INDEX IF NOT EXISTS compute_result_used ON compute_result(used);";
    pub const SAVE_SESSION: &str =
        "INSERT INTO compute_session(name,digest,evidence) VALUES(?1,?2,?3)
         ON CONFLICT(name) DO UPDATE SET digest=excluded.digest,evidence=excluded.evidence";
    pub const SESSION: &str = "SELECT digest,evidence FROM compute_session WHERE name=?1";
    pub const NEXT_USE: &str = "SELECT coalesce(max(used),0)+1 FROM compute_result";
    pub const TOUCH: &str = "UPDATE compute_result SET used=?2 WHERE cause=?1";
    pub const ADD: &str =
        "INSERT INTO compute_result(cause,digest,identity,used,value) VALUES(?1,?2,?3,?4,?5)";
    pub const RESULT: &str = "SELECT digest,identity,value FROM compute_result WHERE cause=?1";
    pub const DROP: &str = "DELETE FROM compute_result WHERE cause=?1";
    /// Keep the most recently used results that fit.
    pub const EVICT: &str = "DELETE FROM compute_result WHERE sequence IN (
        SELECT sequence FROM (SELECT sequence, sum(length(value))
          OVER (ORDER BY used DESC, sequence DESC) AS held FROM compute_result)
        WHERE held > ?1)";
    pub const HELD: &str = "SELECT coalesce(sum(length(value)),0) FROM compute_result";
}
/// Leads the digest of each kind of stored data.
mod domain {
    use super::Layout;

    /// A session or an evolution. Neither passes for the other.
    pub struct Kind {
        plain: &'static [u8],
        withdrawn: &'static [u8],
    }
    impl Kind {
        pub fn of(&self, layout: Layout) -> &'static [u8] {
            match layout {
                Layout::Plain => self.plain,
                Layout::Withdrawn => self.withdrawn,
            }
        }
    }
    pub const SESSION: Kind = Kind {
        plain: b"knotrail.compute.evidence.1",
        withdrawn: b"knotrail.compute.evidence.2",
    };
    pub const EVOLUTION: Kind = Kind {
        plain: b"knotrail.compute.evolution.1",
        withdrawn: b"knotrail.compute.evolution.2",
    };
    pub const RESULT: &[u8] = b"knotrail.compute.result.1";
}

/// How evidence is laid out. A reader that ignored withdrawals would give wrong
/// results, so they have a layout that older versions refuse.
#[derive(Clone, Copy)]
enum Layout {
    Plain,
    /// Ends with the places of withdrawn observations.
    Withdrawn,
}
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
/// The first commit and everything supplied since.
type Saved<V> = (Pin, Evidence<V>);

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
    db: Mutex<Connection>,
    codec: C,
    capacity: u64,
    /// Results found damaged, to be replaced by the next save.
    damaged: Mutex<Vec<Pin>>,
    rejected: AtomicU64,
}
fn digest<const N: usize>(domain: &[u8], fields: [&[u8]; N]) -> Pin {
    let mut h = Sha256::new_with_prefix(domain);
    for field in fields {
        h.update((field.len() as u64).to_le_bytes());
        h.update(field);
    }
    h.finalize().into()
}
/// Every write is a transaction, so a panic elsewhere leaves nothing torn.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
impl<C: Codec> Archive<C> {
    /// Create or open an archive that keeps at most this many bytes of
    /// encoded results. Evidence is kept in full and does not count.
    pub fn open(file: &Path, codec: C, capacity: u64) -> Result<Self, Failure> {
        let db = Connection::open(file)?;
        db.execute_batch(sql::SCHEMA)?;
        Ok(Self {
            db: Mutex::new(db),
            codec,
            capacity,
            damaged: Mutex::default(),
            rejected: AtomicU64::new(0),
        })
    }
    /// Save a session under a name, replacing any earlier one. Results shared
    /// with other sessions are stored once.
    ///
    /// The graph is not included. Publish its commit first, because resuming
    /// needs that exact revision.
    pub fn save<O>(&self, name: &str, session: &Session<O>) -> Result<(), Failure>
    where
        O: Operations<Value = C::Value>,
    {
        self.store(name, &domain::SESSION, session)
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
        self.store(name, &domain::EVOLUTION, evolution.session())
    }
    fn store<O>(&self, name: &str, kind: &domain::Kind, session: &Session<O>) -> Result<(), Failure>
    where
        O: Operations<Value = C::Value>,
    {
        let layout = match session.state().evidence.withdrawn.is_empty() {
            true => Layout::Plain,
            false => Layout::Withdrawn,
        };
        let evidence = self.encode(session.pin(0)?, session.state(), layout);
        let mut db = lock(&self.db);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = digest(kind.of(layout), [name.as_bytes(), &evidence]);
        tx.execute(sql::SAVE_SESSION, params![name, id, evidence])?;
        for cause in lock(&self.damaged).drain(..) {
            tx.execute(sql::DROP, [cause])?;
        }
        let used: i64 = tx.query_row(sql::NEXT_USE, [], |r| r.get(0))?;
        {
            let mut touch = tx.prepare(sql::TOUCH)?;
            let mut add = tx.prepare(sql::ADD)?;
            for kept in session.held() {
                // What an operation waits for is found out again for free.
                let Held::Value { identity, value } = &kept.held else {
                    continue;
                };
                if touch.execute(params![kept.cause, used])? == 0 {
                    let value = self.codec.encode(value);
                    let id = digest(domain::RESULT, [&kept.cause, identity, &value]);
                    add.execute(params![kept.cause, id, identity, used, value])?;
                }
            }
        }
        let capacity = i64::try_from(self.capacity).unwrap_or(i64::MAX);
        tx.execute(sql::EVICT, [capacity])?;
        Ok(tx.commit()?)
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
        let Some((revision, evidence)) = self.evidence(name, &domain::SESSION)? else {
            return Ok(None);
        };
        let graph = Graph::open(store, revision)?;
        for id in evidence.occurrences() {
            graph.get(id)?;
        }
        let session = Session::resume(ops, &graph, limits, evidence, self.clone())?;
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
        let Some((base, evidence)) = self.evidence(name, &domain::EVOLUTION)? else {
            return Ok(None);
        };
        let graph = Graph::open(store, base)?;
        let session = Session::resume(ops, &graph, limits, evidence, self.clone())?;
        Ok(Some(
            Evolution::resume(session, store).map_err(Unresumed::Refused)?,
        ))
    }
    fn evidence(
        &self,
        name: &str,
        kind: &domain::Kind,
    ) -> Result<Option<Saved<C::Value>>, Failure> {
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        let found = lock(&self.db).query_row(sql::SESSION, [name], row);
        let Some((id, bytes)): Option<(Pin, Vec<u8>)> = found.optional()? else {
            return Ok(None);
        };
        let is_of = |layout: &Layout| digest(kind.of(*layout), [name.as_bytes(), &bytes]) == id;
        let layout = [Layout::Plain, Layout::Withdrawn].into_iter().find(is_of);
        Ok(Some(self.decode(&bytes, layout.ok_or(Error::Invalid)?)?))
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
    fn encode(&self, revision: Pin, state: &State<C::Value>, layout: Layout) -> Vec<u8> {
        let evidence = &state.evidence;
        let mut w = Writer::new();
        w.raw(&revision);
        w.u64(evidence.ticks());
        for tick in &evidence.observations {
            w.u64(tick.len() as u64);
            for (id, value) in tick {
                w.u64(*id);
                w.blob(&self.codec.encode(value));
            }
        }
        w.u64(evidence.replacements.len() as u64);
        for ((tick, id), value) in &evidence.replacements {
            w.u64(*tick);
            w.u64(*id);
            w.blob(&self.codec.encode(value));
        }
        if let Layout::Withdrawn = layout {
            w.u64(evidence.withdrawn.len() as u64);
            for (tick, id) in &evidence.withdrawn {
                w.u64(*tick);
                w.u64(*id);
            }
        }
        w.finish()
    }
    fn decode(&self, bytes: &[u8], layout: Layout) -> Result<Saved<C::Value>, Error> {
        let mut r = Reader::new(bytes);
        let value = |r: &mut Reader<'_>| {
            let value = self.codec.decode(r.blob()?);
            value.map(Arc::new).ok_or(Error::Unsupported)
        };
        let revision = r.pin()?;
        let mut evidence = Evidence::default();
        for _ in 0..r.u64()? {
            let mut tick = ByOccurrence::new();
            for _ in 0..r.u64()? {
                tick.insert(r.u64()?, value(&mut r)?);
            }
            evidence.observations.push(tick);
        }
        for _ in 0..r.u64()? {
            let place = (r.u64()?, r.u64()?);
            evidence.replacements.insert(place, value(&mut r)?);
        }
        if let Layout::Withdrawn = layout {
            for _ in 0..r.u64()? {
                evidence.withdrawn.insert((r.u64()?, r.u64()?));
            }
        }
        r.finish()?;
        Ok((revision, evidence))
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
        let is_intact = digest(domain::RESULT, [cause, &identity, &bytes]) == id;
        let value = is_intact.then(|| self.codec.decode(&bytes)).flatten();
        let value = Arc::new(value.ok_or(Error::Invalid)?);
        Ok(Some(Kept {
            cause: *cause,
            held: Held::Value { identity, value },
        }))
    }
}
impl<C: Codec> Recall<C::Value> for Archive<C> {
    fn recall(&self, cause: &Pin) -> Option<Kept<C::Value>> {
        self.find(cause).unwrap_or_else(|_| {
            self.rejected.fetch_add(1, Ordering::Relaxed);
            lock(&self.damaged).push(*cause);
            None
        })
    }
}
