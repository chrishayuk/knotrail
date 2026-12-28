//! Evidence that a running session reads again from its log.
use super::lock;
use crate::{
    compute::{
        evidence::{Filed, Reread, Tick},
        log::tables,
        Codec,
    },
    Error,
};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

/// The log of one session. It outlives the [`Sessions`](super::Sessions) that made it.
pub(super) struct Reader<C> {
    pub db: Arc<Mutex<Connection>>,
    pub codec: Arc<C>,
    /// The number of the session in the tables. The digest of an entry says whether it
    /// is still the same one.
    pub session: i64,
}
impl<C: Codec> Reread<C::Value> for Reader<C> {
    fn reread(&self, tick: u64, entry: &Filed) -> Result<(Tick<C::Value>, usize), Error> {
        tables::observed(&lock(&self.db), self.session, tick, entry, &*self.codec)
    }
}
