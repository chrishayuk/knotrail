//! Requests about graphs.
use crate::{
    handles::{self, waited, Held},
    refused::Refused,
    wire::{a_use, count, edit, hex, list, node, option, pin, size, text, unhex},
};
use knotrail::{
    ordered2::{
        commit, import, merge, verify_history, Commit, Durability, Graph, Merged, Repository,
        Store, Verify,
    },
    snapshot::Snapshot,
    Pin,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

type Result<T> = std::result::Result<T, Refused>;

/// Graphs in memory, and the repository they came from if there is one.
pub(crate) struct Shelf {
    store: RwLock<Store<'static>>,
    /// Changes of sessions that read the store while the host runs. Whoever
    /// starts one or wants to write holds this until it has the store. So a
    /// writer waits only if there are none, for calls that end by themselves.
    /// [`TRYING`] while one call has the store for itself and runs the host.
    computing: Mutex<usize>,
    repository: Option<Mutex<Repository>>,
}
/// The store for as long as a session changes.
pub(crate) struct Computing<'s> {
    // Counts down before the store is let go.
    _count: Count<'s>,
    pub store: Reading<'s>,
}
/// The store for one call that writes and runs the host.
pub(crate) struct Trying<'s> {
    // Counts down after the store is let go.
    pub store: RwLockWriteGuard<'s, Store<'static>>,
    _end: End<'s>,
}
struct End<'s>(&'s Mutex<usize>);
impl Drop for End<'_> {
    fn drop(&mut self) {
        *counted(self.0) = 0;
    }
}
const TRYING: usize = usize::MAX;
type Reading<'s> = RwLockReadGuard<'s, Store<'static>>;
struct Count<'s>(&'s Mutex<usize>);
impl Drop for Count<'_> {
    fn drop(&mut self) {
        *counted(self.0) -= 1;
    }
}
/// Nothing can panic under this lock.
fn counted(count: &Mutex<usize>) -> MutexGuard<'_, usize> {
    count.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Shelf {
    /// For a call that asks nothing of the host. It waits for a commit.
    /// While something is tried it refuses: this may be one of its operations.
    pub fn read(&self) -> Result<Reading<'_>> {
        match *counted(&self.computing) {
            TRYING => Err(Refused::busy()),
            _ => waited(self.store.read()),
        }
    }
    /// For a call that may ask the host.
    pub fn compute(&self) -> Result<Computing<'_>> {
        let mut computing = counted(&self.computing);
        if *computing == TRYING {
            return Err(Refused::busy());
        }
        let store = waited(self.store.read())?;
        *computing += 1;
        drop(computing);
        let _count = Count(&self.computing);
        Ok(Computing { _count, store })
    }
    /// For a call that writes and may ask the host. Until it ends, all others that
    /// need the store are refused.
    pub fn alone(&self) -> Result<Trying<'_>> {
        let mut computing = counted(&self.computing);
        if *computing != 0 {
            return Err(Refused::busy());
        }
        let store = waited(self.store.write())?;
        *computing = TRYING;
        drop(computing);
        let _end = End(&self.computing);
        Ok(Trying { store, _end })
    }
    /// Wait for other calls, but refuse while a session computes: this may be
    /// one of its operations, or something that an operation waits for.
    fn write(&self) -> Result<RwLockWriteGuard<'_, Store<'static>>> {
        match *counted(&self.computing) {
            0 => waited(self.store.write()),
            _ => Err(Refused::busy()),
        }
    }
    /// Publish a prepared commit if a branch is named, and keep it in memory.
    fn add(
        &self,
        branch: &Value,
        prepare: impl FnOnce(&Store<'_>) -> Result<Commit>,
    ) -> Result<Value> {
        let mut store = self.write()?;
        let branch = option(branch, |name| {
            let name = name.as_str();
            name.ok_or_else(|| Refused::request("branch must be text"))
        })?;
        let commit = prepare(&store)?;
        if let Some(branch) = branch {
            waited(self.repository()?.lock())?.publish(branch, &commit, &[])?;
        }
        Ok(hex(&commit.admit(&mut store)?).into())
    }
    fn repository(&self) -> Result<&Mutex<Repository>> {
        let repository = self.repository.as_ref();
        repository.ok_or_else(|| Refused::request("a store in memory has no branches"))
    }
}
pub(crate) fn find(request: &Value) -> Result<Arc<Shelf>> {
    match handles::find(count(request, "store")?)? {
        Held::Store(shelf) => Ok(shelf),
        Held::Session(_) => Err(Refused::request("this handle is a session")),
    }
}
/// An empty store in memory, or a repository that is there.
pub(crate) fn open(request: &Value) -> Result<Value> {
    let repository = option(&request["path"], |_| {
        let path = Path::new(text(request, "path")?);
        Ok(Repository::open(path, Durability::Device)?)
    })?;
    shelve(repository)
}
/// A new repository.
pub(crate) fn create(request: &Value) -> Result<Value> {
    let path = Path::new(text(request, "path")?);
    shelve(Some(Repository::create(path, Durability::Device)?))
}
fn shelve(repository: Option<Repository>) -> Result<Value> {
    let store = match &repository {
        Some(repository) => repository.load(Verify::Now)?,
        None => Store::new(),
    };
    Ok(handles::open(Held::Store(Arc::new(Shelf {
        store: RwLock::new(store),
        computing: Mutex::default(),
        repository: repository.map(Mutex::new),
    })))
    .into())
}
pub(crate) fn heads(request: &Value) -> Result<Value> {
    let shelf = find(request)?;
    let heads = waited(shelf.repository()?.lock())?.branches()?;
    let head = |(name, tip): (String, Pin)| json!([name, hex(&tip)]);
    Ok(heads.into_iter().map(head).collect())
}
pub(crate) fn branch(request: &Value) -> Result<Value> {
    let shelf = find(request)?;
    let name = text(request, "name")?;
    let tip = match (&request["from"], option(&request["commit"], pin)?) {
        (Value::Null, Some(commit)) => {
            let store = shelf.read()?;
            waited(shelf.repository()?.lock())?.branch_at(name, commit, &store)?
        }
        (_, None) => waited(shelf.repository()?.lock())?.branch(name, text(request, "from")?)?,
        _ => return Err(Refused::request("a branch starts in one place")),
    };
    Ok(hex(&tip).into())
}
pub(crate) fn attach(request: &Value) -> Result<Value> {
    let (bytes, expected) = (unhex(&request["segment"])?, pin(&request["pin"])?);
    let shelf = find(request)?;
    shelf.write()?.attach(bytes, expected, Verify::Now)?;
    Ok(Value::Null)
}
pub(crate) fn import_snapshot(request: &Value) -> Result<Value> {
    let (bytes, expected) = (unhex(&request["snapshot"])?, pin(&request["pin"])?);
    let snapshot = Snapshot::open(&bytes, expected, bytes.len())?;
    find(request)?.add(&request["branch"], |store| Ok(import(store, snapshot)?))
}
pub(crate) fn commit_edits(request: &Value) -> Result<Value> {
    let parents = list(request, "parents")?.iter().map(pin);
    let parents = parents.collect::<Result<Vec<_>>>()?;
    let edits = list(request, "edits")?.iter().map(edit);
    let edits = edits.collect::<Result<Vec<_>>>()?;
    find(request)?.add(&request["branch"], |store| {
        Ok(commit(store, &parents, &edits)?)
    })
}
pub(crate) fn merge_commits(request: &Value) -> Result<Value> {
    let (ours, theirs) = (pin(&request["ours"])?, pin(&request["theirs"])?);
    let commits = size(request, "commits")?;
    find(request)?.add(&request["branch"], |store| {
        match merge(store, ours, theirs, commits)? {
            Merged::Clean(commit) => Ok(commit),
            Merged::Conflicts(conflicts) => Err(Refused::conflicts(&conflicts)),
        }
    })
}
/// Check a commit and all its ancestors. Returns how many there are.
pub(crate) fn verify(request: &Value) -> Result<Value> {
    let (tip, commits) = (pin(&request["commit"])?, size(request, "commits")?);
    let count = verify_history(&*find(request)?.read()?, tip, commits)?;
    Ok(count.into())
}
fn viewed(request: &Value, view: impl FnOnce(Graph<'_>) -> Result<Value>) -> Result<Value> {
    let commit = pin(&request["commit"])?;
    let shelf = find(request)?;
    let store = shelf.read()?;
    view(Graph::open(&store, commit)?)
}
pub(crate) fn describe(request: &Value) -> Result<Value> {
    viewed(request, |graph| {
        let (nodes, uses) = graph.counts()?;
        let parents = graph.parents()?;
        Ok(json!({
            "state": hex(&graph.state()),
            "parents": parents.iter().map(|pin| hex(pin)).collect::<Vec<_>>(),
            "nodes": nodes,
            "uses": uses,
        }))
    })
}
pub(crate) fn nodes(request: &Value) -> Result<Value> {
    viewed(request, |graph| {
        Ok(graph.nodes()?.iter().map(node).collect())
    })
}
pub(crate) fn row(request: &Value) -> Result<Value> {
    let id = count(request, "node")?;
    viewed(request, |graph| {
        Ok(graph.row(id)?.uses().iter().map(a_use).collect())
    })
}
