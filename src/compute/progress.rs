//! How much of a session an archive already holds.
#![cfg_attr(not(feature = "sqlite"), allow(dead_code))]
use crate::snapshot::Pin;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Tells one open archive from another.
pub(super) type ArchiveId = Arc<()>;

/// The last save, as long as everything it wrote still describes the session.
/// Others can have changed the file since, which only the file can tell.
pub(super) struct Saved {
    pub archive: ArchiveId,
    pub name: String,
    /// Digest of what is stored under the name. Another one there means that
    /// somebody else saved in between.
    pub head: Pin,
    pub ticks: u64,
    /// Digest of all ticks up to there.
    pub chain: Pin,
    /// What the file said then about commits by others. While it says the same,
    /// nobody else wrote anything. Only the same connection can compare it, which
    /// [`Saved::is_in`] makes sure of.
    pub version: i64,
    /// How many results the file had ever lost, including what that save dropped.
    pub lost: i64,
    /// Causes of results that came to hold since then.
    pub fresh: BTreeSet<Pin>,
    /// Causes of results that hold and had no room.
    pub waiting: BTreeSet<Pin>,
    /// Causes of results that ceased to hold since then. Some may hold again.
    pub replaced: BTreeSet<Pin>,
}
impl Saved {
    pub fn is_in(&self, archive: &ArchiveId, name: &str) -> bool {
        Arc::ptr_eq(&self.archive, archive) && self.name == name
    }
}
/// Nothing is followed before the first save.
#[derive(Default)]
pub(super) struct Progress(Mutex<Option<Saved>>);
impl Progress {
    fn saved(&mut self) -> Option<&mut Saved> {
        let saved = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        saved.as_mut()
    }
    /// A result came to hold.
    pub fn add(&mut self, cause: Pin) {
        if let Some(saved) = self.saved() {
            saved.fresh.insert(cause);
        }
    }
    /// A result holds nowhere any more.
    pub fn drop(&mut self, cause: &Pin) {
        if let Some(saved) = self.saved() {
            saved.fresh.remove(cause);
            saved.waiting.remove(cause);
            saved.replaced.insert(*cause);
        }
    }
    /// Keep only what still holds.
    pub fn retain(&mut self, holds: impl Fn(&Pin) -> bool) {
        if let Some(saved) = self.saved() {
            saved.fresh.retain(&holds);
            saved.waiting.retain(holds);
        }
    }
    /// Ticks from this one on are forgotten.
    pub fn truncate(&mut self, ticks: u64) {
        if self.saved().is_some_and(|saved| ticks < saved.ticks) {
            *self = Self::default();
        }
    }
    pub fn lock(&self) -> MutexGuard<'_, Option<Saved>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
