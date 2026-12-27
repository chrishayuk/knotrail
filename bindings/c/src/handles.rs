//! What a host has open, by number. A number is never given twice, so one that
//! is used after closing finds nothing, and no pointer can dangle.
use crate::{refused::Refused, sessions::Running, stores::Shelf};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, LockResult, Mutex, MutexGuard, PoisonError, TryLockError},
};

#[derive(Clone)]
pub(crate) enum Held {
    Store(Arc<Shelf>),
    Session(Arc<Running>),
}
#[derive(Default)]
struct Handles {
    last: u64,
    held: HashMap<u64, Held>,
}
static HANDLES: LazyLock<Mutex<Handles>> = LazyLock::new(Mutex::default);

/// Nothing that can panic or call the host happens under this lock.
fn handles() -> MutexGuard<'static, Handles> {
    HANDLES.lock().unwrap_or_else(PoisonError::into_inner)
}
pub(crate) fn open(held: Held) -> u64 {
    let mut handles = handles();
    handles.last += 1;
    let handle = handles.last;
    handles.held.insert(handle, held);
    handle
}
pub(crate) fn find(handle: u64) -> Result<Held, Refused> {
    handles()
        .held
        .get(&handle)
        .cloned()
        .ok_or_else(Refused::closed)
}
/// A call that is still running keeps what it uses until it ends.
pub(crate) fn close(handle: u64) -> Result<(), Refused> {
    let held = handles().held.remove(&handle);
    held.map(drop).ok_or_else(Refused::closed)
}
/// Take a lock or refuse, where the call that has the lock may be the one that
/// led here through the host. Waiting for that would last forever.
pub(crate) fn taken<G>(lock: Result<G, TryLockError<G>>) -> Result<G, Refused> {
    lock.map_err(|error| match error {
        TryLockError::WouldBlock => Refused::busy(),
        TryLockError::Poisoned(_) => Refused::panicked(PANICKED),
    })
}
/// Wait for a lock that nobody keeps while the host runs.
pub(crate) fn waited<G>(lock: LockResult<G>) -> Result<G, Refused> {
    lock.map_err(|_| Refused::panicked(PANICKED))
}
const PANICKED: &str = "an earlier call panicked in this";
