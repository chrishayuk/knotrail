//! How much of a session an archive already holds.
#![cfg_attr(not(feature = "sqlite"), allow(dead_code))]
use crate::Pin;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Tells one open archive from another.
pub(super) type ArchiveId = Arc<()>;
/// Where a result was read from that is in use there.
#[derive(Clone, Debug)]
pub(super) struct SavedIn {
    pub archive: ArchiveId,
    /// Its encoded size.
    pub bytes: u64,
}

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
    /// Causes and encoded bytes of results that came to hold since then and that
    /// the archive had in use. Nothing new may take their room.
    pub found: BTreeMap<Pin, u64>,
    /// Causes of those found before earlier saves, and when that was. The file
    /// does not say yet that they were used again. It has to before it drops
    /// anything, or what every restart reads would go first. Until then nobody
    /// needs to know, and to say it costs a write for each.
    pub unmarked: BTreeMap<Pin, i64>,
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
    /// A result that came to hold was read from an archive.
    pub fn found(&mut self, cause: &Pin, place: &SavedIn) {
        let saved = self.saved();
        if let Some(saved) = saved.filter(|saved| Arc::ptr_eq(&saved.archive, &place.archive)) {
            // Several places can share it.
            if saved.fresh.remove(cause) {
                saved.found.insert(*cause, place.bytes);
            }
            // The last save does not know yet that it ever ceased to hold.
            saved.replaced.remove(cause);
        }
    }
    /// A result holds nowhere any more.
    pub fn drop(&mut self, cause: &Pin) {
        if let Some(saved) = self.saved() {
            saved.fresh.remove(cause);
            saved.waiting.remove(cause);
            saved.found.remove(cause);
            saved.unmarked.remove(cause);
            saved.replaced.insert(*cause);
        }
    }
    /// A result is not here any more, but it was not replaced: a saved row stays right.
    pub fn forget(&mut self, cause: &Pin) {
        if let Some(saved) = self.saved() {
            saved.fresh.remove(cause);
            saved.waiting.remove(cause);
            saved.found.remove(cause);
            saved.unmarked.remove(cause);
        }
    }
    /// Keep only what still holds.
    pub fn retain(&mut self, holds: impl Fn(&Pin) -> bool) {
        if let Some(saved) = self.saved() {
            saved.fresh.retain(&holds);
            saved.waiting.retain(&holds);
            saved.found.retain(|cause, _| holds(cause));
            saved.unmarked.retain(|cause, _| holds(cause));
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
