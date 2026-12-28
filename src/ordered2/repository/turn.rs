//! Within a process, one opening of a file at a time.
use crate::ordered2::place::{directory, target};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

/// The files that are being opened.
static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static LEFT: Condvar = Condvar::new();

/// Held while a file is judged and until it is open. If a thread began to write while
/// another one only looks, SQLite would refuse its writes. Other files do not wait.
pub(super) struct Turn(PathBuf);
impl Turn {
    /// Wait until nobody else in this process opens the file. Do not ask for a second
    /// one of the same file while this is held.
    pub fn at(file: &Path) -> Self {
        let file = one_name(file);
        let mut busy = LEFT
            .wait_while(names(), |busy| busy.contains(&file))
            .unwrap_or_else(PoisonError::into_inner);
        busy.insert(file.clone());
        Self(file)
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        names().remove(&self.0);
        LEFT.notify_all();
    }
}
/// The same for every spelling of a path. Of a file that is not there yet, only the
/// directory can say it.
fn one_name(file: &Path) -> PathBuf {
    let file = target(file);
    let in_directory = || {
        let directory = fs::canonicalize(directory(&file)).ok()?;
        Some(directory.join(file.file_name()?))
    };
    let whole = fs::canonicalize(&file).ok();
    whole.or_else(in_directory).unwrap_or(file)
}
fn names() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    BUSY.lock().unwrap_or_else(PoisonError::into_inner)
}
#[test]
fn only_the_same_file_waits() {
    let (one, other) = (Path::new("turn-one"), Path::new("turn-other"));
    let absolute = std::env::current_dir().unwrap().join("src/../turn-one");
    let first = Turn::at(&absolute);
    drop(Turn::at(other));
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _second = Turn::at(one);
            tell.send(()).unwrap();
        });
        let soon = std::time::Duration::from_millis(50);
        assert!(told.recv_timeout(soon).is_err());
        drop(first);
        told.recv().unwrap();
    });
}
