//! Requests about computation.
use crate::{
    boundary::Host,
    bounds::{self, Flag},
    handles::{self, taken, Held},
    operations::{named, Hosted, Raw},
    refused::Refused,
    stores::{self, Shelf},
    wire::{count, hex, list, only, option, pin, text, unhex},
};
use knotrail::{
    compute::{Archive, Outcome, Refusal, Session, Status, Trace},
    ordered2::{Failure, Graph},
    Error, Id, Pin,
};
use serde_json::{json, Value};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex},
};

type Result<T> = std::result::Result<T, Refused>;

/// A session that is open.
pub(crate) struct Running {
    /// Outside the lock, so that another thread can raise it.
    stop: Flag,
    shelf: Arc<Shelf>,
    active: Mutex<Active>,
}
struct Active {
    session: Session<Hosted>,
    /// Where it was last saved. Saving there again writes only what is new.
    archive: Option<(PathBuf, u64, Arc<Archive<Raw>>)>,
}
#[cfg(test)]
impl Running {
    pub fn is_attached(&self) -> bool {
        self.active
            .lock()
            .unwrap()
            .session
            .operations()
            .is_attached()
    }
}
fn find(request: &Value) -> Result<Arc<Running>> {
    match handles::find(count(request, "session")?)? {
        Held::Session(running) => Ok(running),
        Held::Store(_) => Err(Refused::request("this handle is a store")),
    }
}
fn start(shelf: Arc<Shelf>, stop: Flag, active: Active) -> Value {
    handles::open(Held::Session(Arc::new(Running {
        stop,
        shelf,
        active: Mutex::new(active),
    })))
    .into()
}
pub(crate) fn open(request: &Value) -> Result<Value> {
    let (shelf, stop) = (stores::find(request)?, Flag::default());
    let operations = Hosted::new(&request["operations"])?;
    let (commit, options) = (pin(&request["commit"])?, bounds::options(request, &stop)?);
    let session = {
        let store = shelf.read()?;
        Session::new(operations, &Graph::open(&store, commit)?, options)?
    };
    let archive = None;
    Ok(start(shelf, stop, Active { session, archive }))
}
pub(crate) fn resume(request: &Value) -> Result<Value> {
    let (shelf, stop) = (stores::find(request)?, Flag::default());
    let operations = Hosted::new(&request["operations"])?;
    let options = bounds::options(request, &stop)?;
    let path = PathBuf::from(text(request, "path")?);
    // Opening an archive would create it.
    if !path.try_exists().map_err(Failure::Io)? {
        return Err(Failure::Io(ErrorKind::NotFound.into()).into());
    }
    let capacity = bounds::capacity(request)?;
    let archive = Arc::new(Archive::open(&path, Raw, capacity)?);
    let session = {
        let store = shelf.read()?;
        archive.resume(text(request, "name")?, operations, &store, options)?
    };
    let session = session.ok_or(Error::Missing)?;
    let archive = Some((path, capacity, archive));
    Ok(start(shelf, stop, Active { session, archive }))
}
/// Change a session with the host at hand.
fn change(
    request: &Value,
    host: Option<Host>,
    commit: Option<Pin>,
    run: impl FnOnce(&mut Session<Hosted>, &Graph<'_>) -> std::result::Result<Trace, Refusal<String>>,
) -> Result<Value> {
    let running = find(request)?;
    let mut active = taken(running.active.try_lock())?;
    let computing = running.shelf.compute()?;
    let session = &mut active.session;
    let graph = Graph::open(&computing.store, commit.unwrap_or(session.revision()))?;
    running.stop.store(false, Relaxed);
    session.operations().attach(host);
    let outcome = run(session, &graph);
    session.operations().attach(None);
    Ok(outcome?.events().map(event).collect())
}
fn event((tick, node, outcome): (u64, Id, Outcome)) -> Value {
    let (name, cause) = match outcome {
        Outcome::Ran(cause) => ("ran", cause),
        Outcome::SameCause(cause) => ("same_cause", cause),
        Outcome::NewProvenance(cause) => ("new_provenance", cause),
        Outcome::Unread(cause) => ("unread", cause),
        Outcome::Remembered(cause) => ("remembered", cause),
        Outcome::Recalled(cause) => ("recalled", cause),
        Outcome::Replaced(cause) => ("replaced", cause),
        Outcome::Suspended(cause) => ("suspended", cause),
        Outcome::NotExamined => return json!([tick, node, "not_examined", null]),
        // A name of its own is for a later version of this boundary.
        _ => return json!([tick, node, "other", null]),
    };
    json!([tick, node, name, hex(&cause)])
}
pub(crate) fn observe(request: &Value, host: Option<Host>) -> Result<Value> {
    let values = list(request, "values")?.iter();
    let values = values.map(|value| {
        only(value, "a value", &["node", "value"])?;
        Ok((count(value, "node")?, unhex(&value["value"])?))
    });
    let values = values.collect::<Result<Vec<_>>>()?;
    change(request, host, None, |session, graph| {
        session.observe(graph, values)
    })
}
pub(crate) fn intervene(request: &Value, host: Option<Host>) -> Result<Value> {
    let (tick, node) = (count(request, "tick")?, count(request, "node")?);
    let value = option(&request["value"], unhex)?;
    change(request, host, None, |session, graph| {
        session.intervene(graph, tick, node, value)
    })
}
pub(crate) fn revise(request: &Value, host: Option<Host>) -> Result<Value> {
    let commit = pin(&request["commit"])?;
    change(request, host, Some(commit), |session, graph| {
        session.revise(graph)
    })
}
pub(crate) fn settle(request: &Value, host: Option<Host>) -> Result<Value> {
    change(request, host, None, |session, graph| session.settle(graph))
}
/// What a defect in the engine would do, for the tests.
#[cfg(any(test, feature = "panic"))]
pub(crate) fn panic(request: &Value) -> Result<Value> {
    change(request, None, None, |_, _| panic!("asked to panic"))
}
pub(crate) fn describe(request: &Value) -> Result<Value> {
    let running = find(request)?;
    let active = taken(running.active.try_lock())?;
    let session = &active.session;
    Ok(json!({"commit": hex(&session.revision()), "ticks": session.ticks()}))
}
pub(crate) fn results(request: &Value) -> Result<Value> {
    let (running, tick) = (find(request)?, count(request, "tick")?);
    let active = taken(running.active.try_lock())?;
    let session = &active.session;
    let result = |node: &Value| {
        let node = node.as_u64();
        let node = node.ok_or_else(|| Refused::request("an occurrence is named by its ID"))?;
        let Some(status) = session.status(tick, node) else {
            return Ok(Value::Null);
        };
        let (value, waits) = match status {
            Status::Value(value) => (Some(hex(value)), None),
            Status::Pending(waits) => (None, Some(waits.iter().map(named).collect::<Vec<_>>())),
            Status::Lost => return Err(knotrail::Error::Missing.into()),
        };
        Ok(json!({
            "value": value,
            "waits": waits,
            "cause": session.cause(tick, node).map(|pin| hex(&pin)),
            "provenance": session.provenance(tick, node).map(|pin| hex(&pin)),
        }))
    };
    list(request, "nodes")?.iter().map(result).collect()
}
pub(crate) fn save(request: &Value) -> Result<Value> {
    let (path, name) = (Path::new(text(request, "path")?), text(request, "name")?);
    let capacity = bounds::capacity(request)?;
    let running = find(request)?;
    let active = &mut *taken(running.active.try_lock())?;
    let held = active.archive.take();
    let held = held.filter(|(at, most, _)| at == path && *most == capacity);
    let (_, _, archive) = active.archive.insert(match held {
        Some(held) => held,
        None => {
            let archive = Archive::open(path, Raw, capacity)?;
            (path.to_path_buf(), capacity, Arc::new(archive))
        }
    });
    archive.save(name, &active.session)?;
    Ok(Value::Null)
}
/// End the change that is running. Without one this does nothing.
pub(crate) fn stop(request: &Value) -> Result<Value> {
    find(request)?.stop.store(true, Relaxed);
    Ok(Value::Null)
}
pub(crate) fn is_stopped(request: &Value) -> Result<Value> {
    Ok(find(request)?.stop.load(Relaxed).into())
}
