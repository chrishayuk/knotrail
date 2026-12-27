//! Requests about computation.
use crate::{
    boundary::Host,
    bounds::{self, Flag},
    handles::{self, taken, Held},
    operations::{named, Hosted, Raw},
    refused::Refused,
    stores::{self, Shelf},
    wire::{count, flag, hex, list, only, option, pin, text, unhex},
};
use knotrail::{
    compute::{
        Archive, Budget, Evaluation, Options, Outcome, Refusal, Session, Spent, Status, Trace, Work,
    },
    ordered2::{Failure, Graph, Store},
    Error, Id, Pin,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{absolute, Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex},
    time::Duration,
};

type Result<T> = std::result::Result<T, Refused>;

const SAVED: &str = "SELECT digest FROM compute_session WHERE name=?1";
/// How long to wait for somebody who is saving.
const PATIENCE: Duration = Duration::from_secs(5);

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
    archive: Option<Kept>,
    /// What the last change took, if it was several for the engine.
    spent: Option<Spent>,
    /// The digest of what was last saved, by file and name.
    saved: BTreeMap<(PathBuf, String), Pin>,
}
impl Active {
    fn new(session: Session<Hosted>, archive: Option<Kept>) -> Self {
        Self {
            session,
            archive,
            spent: None,
            saved: BTreeMap::new(),
        }
    }
}
/// An archive that is open.
struct Kept {
    path: PathBuf,
    capacity: u64,
    archive: Arc<Archive<Raw>>,
}
impl Kept {
    fn open(path: PathBuf, capacity: u64) -> Result<Self> {
        let archive = Arc::new(Archive::open(&path, Raw, capacity)?);
        Ok(Self {
            path,
            capacity,
            archive,
        })
    }
}
/// A path as it is meant now, whatever directory the process goes to later.
fn located(request: &Value) -> Result<PathBuf> {
    Ok(absolute(text(request, "path")?).map_err(Failure::Io)?)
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
    Ok(start(shelf, stop, Active::new(session, None)))
}
pub(crate) fn resume(request: &Value) -> Result<Value> {
    let (shelf, stop) = (stores::find(request)?, Flag::default());
    let operations = Hosted::new(&request["operations"])?;
    let options = bounds::options(request, &stop)?;
    let path = located(request)?;
    // Opening an archive would create it.
    if !path.try_exists().map_err(Failure::Io)? {
        return Err(Failure::Io(ErrorKind::NotFound.into()).into());
    }
    let capacity = bounds::capacity(request)?;
    let kept = Kept::open(path, capacity)?;
    let session = {
        let store = shelf.read()?;
        kept.archive
            .resume(text(request, "name")?, operations, &store, options)?
    };
    let session = session.ok_or(Error::Missing)?;
    Ok(start(shelf, stop, Active::new(session, Some(kept))))
}
/// Change a session with the host at hand, and say what happened.
fn change(
    request: &Value,
    host: Option<Host>,
    commit: Option<Pin>,
    run: impl FnOnce(&mut Session<Hosted>, &Graph<'_>) -> Changed<Trace>,
) -> Result<Value> {
    let trace = attached(request, host, commit, |session, graph, _| {
        run(session, graph)
    })?;
    Ok(trace.events().map(event).collect())
}
type Changed<T> = std::result::Result<T, Refusal<String>>;
/// What a change has besides the session and its graph.
struct Lent<'l> {
    store: &'l Store<'static>,
    /// For a change that is several for the engine: what they took together.
    spent: &'l mut Option<Spent>,
}
/// Add what the last call took.
fn add(total: &mut Option<Spent>, spent: Spent) {
    let total = total.get_or_insert_default();
    let work = |total: &mut Work, new: Work| {
        total.operations = total.operations.saturating_add(new.operations);
        total.reads = total.reads.saturating_add(new.reads);
        total.bytes = total.bytes.saturating_add(new.bytes);
    };
    work(&mut total.logical, spent.logical);
    work(&mut total.physical, spent.physical);
    total.invalidated += spent.invalidated;
    total.undone += spent.undone;
}
/// Lend a session the host for as long as this runs.
fn attached<T>(
    request: &Value,
    host: Option<Host>,
    commit: Option<Pin>,
    run: impl FnOnce(&mut Session<Hosted>, &Graph<'_>, Lent<'_>) -> Changed<T>,
) -> Result<T> {
    let running = find(request)?;
    let active = &mut *taken(running.active.try_lock())?;
    let computing = running.shelf.compute()?;
    let Active { session, spent, .. } = active;
    let graph = Graph::open(&computing.store, commit.unwrap_or(session.revision()))?;
    running.stop.store(false, Relaxed);
    *spent = None;
    session.operations().attach(host);
    let store = &computing.store;
    let outcome = run(session, &graph, Lent { store, spent });
    session.operations().attach(None);
    Ok(outcome?)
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
    let values = observations(&request["values"])?;
    change(request, host, None, |session, graph| {
        session.observe(graph, values)
    })
}
/// The values of one tick, by occurrence.
pub(crate) fn observations(values: &Value) -> Result<Vec<(Id, Vec<u8>)>> {
    let values = values.as_array();
    let values = values.ok_or_else(|| Refused::request("values must be a list"))?;
    let values = values.iter().map(|value| {
        only(value, "a value", &["node", "value"])?;
        Ok((count(value, "node")?, unhex(&value["value"])?))
    });
    values.collect()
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
pub(crate) fn demand(request: &Value, host: Option<Host>) -> Result<Value> {
    let (tick, nodes) = (count(request, "tick")?, ids(request, "nodes")?);
    change(request, host, None, |session, graph| {
        session.demand(graph, tick, nodes)
    })
}
pub(crate) fn ids(from: &Value, name: &str) -> Result<Vec<Id>> {
    let ids: Option<_> = list(from, name)?.iter().map(Value::as_u64).collect();
    ids.ok_or_else(|| Refused::request("an occurrence is named by its ID"))
}
/// Something put in place of a result, or None to take that back.
struct Replacement {
    tick: u64,
    node: Id,
    value: Option<Vec<u8>>,
}
impl Replacement {
    fn read(from: &Value) -> Result<Self> {
        only(from, "a value", &["tick", "node", "value"])?;
        Ok(Self {
            tick: count(from, "tick")?,
            node: count(from, "node")?,
            value: option(&from["value"], unhex)?,
        })
    }
}
fn replacements(request: &Value) -> Result<Vec<Replacement>> {
    let values = list(request, "values")?.iter();
    values.map(Replacement::read).collect()
}
/// Run something that marks what it changes, and compute later.
fn on_demand<T>(session: &mut Session<Hosted>, run: impl FnOnce(&mut Session<Hosted>) -> T) -> T {
    let before = session.options().evaluation;
    let compute = |session: &mut Session<Hosted>, when: Evaluation| {
        session.change_options(|options| options.evaluation = when);
    };
    compute(session, Evaluation::OnDemand);
    let out = run(session);
    compute(session, before);
    out
}
/// Run something that is no part of what a call may take, so nothing bounds or
/// stops it.
fn unbounded<T>(session: &mut Session<Hosted>, run: impl FnOnce(&mut Session<Hosted>) -> T) -> T {
    let bounded = session.options().clone();
    session.change_options(|options| {
        (options.budget, options.operations) = (Budget::UNLIMITED, usize::MAX);
    });
    let out = run(session);
    session.change_options(|options| *options = bounded);
    out
}
/// Mark several results on demand, all or none. They are tried first, because a
/// result in doubt does not tell whether it was replaced before, which taking
/// back would need. What was allowed then is done without asking again.
fn mark(
    session: &mut Session<Hosted>,
    graph: &Graph<'_>,
    values: Vec<Replacement>,
    spent: &mut Option<Spent>,
) -> Changed<Trace> {
    session.probe(|probe| {
        values.iter().try_for_each(|new| {
            let marked = probe.intervene(graph, new.tick, new.node, new.value.clone());
            marked.map(|_| ())
        })
    })?;
    unbounded(session, |session| {
        for new in values {
            session.intervene(graph, new.tick, new.node, new.value)?;
            add(spent, session.spent());
        }
        Ok(Trace::default())
    })
}
/// Replace several results as one change: nothing is computed with only some
/// of them, and a refusal leaves none. If this computes at once, what was in doubt
/// before is computed first, whatever comes of the change.
pub(crate) fn replace(request: &Value, host: Option<Host>) -> Result<Value> {
    let values = replacements(request)?;
    let trace = attached(request, host, None, |session, graph, lent| {
        if session.options().evaluation == Evaluation::OnDemand {
            return mark(session, graph, values, lent.spent);
        }
        session.settle(graph)?;
        let mut before = vec![];
        for new in &values {
            let (tick, node) = (new.tick, new.node);
            let basis = session.basis(graph, tick, node)?;
            let old = basis.filter(|basis| basis.is_replaced);
            let old = old.and_then(|_| session.value(tick, node).cloned());
            before.push(Replacement {
                tick,
                node,
                value: old,
            });
        }
        on_demand(session, |session| {
            let put = |session: &mut Session<Hosted>, values: Vec<Replacement>, spent: &mut _| {
                for new in values {
                    let marked = session.intervene(graph, new.tick, new.node, new.value);
                    add(spent, session.spent());
                    marked?;
                }
                let settled = session.settle(graph);
                add(spent, session.spent());
                settled
            };
            let refusal = match put(session, values, lent.spent) {
                Ok(trace) => return Ok(trace),
                Err(refusal) => refusal,
            };
            // Every result has its old cause again, so this runs nothing. If it is
            // refused all the same, results stay in doubt until something needs
            // them, and none is wrong.
            let _ = unbounded(session, |session| put(session, before, &mut None));
            Err(refusal)
        })
    })?;
    Ok(trace.events().map(event).collect())
}
/// Lend a session, and its store to change. Nobody else can use either meanwhile.
pub(crate) fn trying(
    request: &Value,
    run: impl FnOnce(&Session<Hosted>, &mut Store<'static>) -> Result<Value>,
) -> Result<Value> {
    let running = find(request)?;
    let active = taken(running.active.try_lock())?;
    let mut alone = running.shelf.alone()?;
    running.stop.store(false, Relaxed);
    run(&active.session, &mut alone.store)
}
/// One step of a probe.
enum Tried {
    Observe(Vec<(Id, Vec<u8>)>),
    Replace(Replacement),
    Revise(Pin),
}
/// Try some steps as one change, say what they would do and take them back.
/// What was in doubt before is computed first and stays.
pub(crate) fn probe(request: &Value, host: Option<Host>) -> Result<Value> {
    let (tick, nodes) = (
        option(&request["tick"], |_| count(request, "tick"))?,
        ids(request, "nodes")?,
    );
    let is_waiting_traced = option(&request["blockers"], |_| flag(request, "blockers"))?;
    let is_waiting_traced = is_waiting_traced.unwrap_or(false);
    let steps = list(request, "steps")?;
    let read = steps.iter().map(|step| {
        only(step, "a step", &["observe", "replace", "revise"])?;
        let named: Vec<_> = step.as_object().into_iter().flatten().collect();
        let [(name, value)] = named[..] else {
            return Err(Refused::request("a step does one thing"));
        };
        Ok(match name.as_str() {
            "observe" => Tried::Observe(observations(value)?),
            "replace" => Tried::Replace(Replacement::read(value)?),
            _ => Tried::Revise(pin(value)?),
        })
    });
    let steps = read.collect::<Result<Vec<_>>>()?;
    attached(request, host, None, |session, graph, lent| {
        session.settle(graph)?;
        on_demand(session, |session| {
            session.probe(|probe| {
                let (mut graph, mut spent) = (*graph, None);
                for step in steps {
                    match step {
                        Tried::Observe(values) => probe.observe(&graph, values)?,
                        Tried::Replace(new) => {
                            probe.intervene(&graph, new.tick, new.node, new.value)?
                        }
                        Tried::Revise(commit) => {
                            graph = Graph::open(lent.store, commit)?;
                            probe.revise(&graph)?
                        }
                    };
                    add(&mut spent, probe.spent());
                }
                let trace = probe.settle(&graph)?;
                add(&mut spent, probe.spent());
                let tick = tick.unwrap_or(probe.ticks().saturating_sub(1));
                let effects = probe.effects();
                let effects = effects.iter().map(|effect| {
                    let mut told = json!({
                        "tick": effect.tick,
                        "node": effect.node,
                        "before": effect.before.as_ref().map(stands),
                        "after": effect.after.as_ref().map(stands),
                    });
                    if is_waiting_traced && matches!(effect.after, Some(Status::Pending(_))) {
                        let blockers = probe.blockers(&graph, effect.tick, effect.node)?;
                        told["blockers"] = places(blockers);
                    }
                    Ok::<_, Refusal<String>>(told)
                });
                let effects = effects.collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(json!({
                    "events": trace.events().map(event).collect::<Vec<_>>(),
                    "effects": effects,
                    "results": nodes.iter().map(|node| result(probe, tick, *node)).collect::<Vec<_>>(),
                    "spent": amounts(spent.unwrap_or_default()),
                }))
            })
        })
    })
}
/// What the last call spent, also if it was refused.
pub(crate) fn spent(request: &Value) -> Result<Value> {
    let running = find(request)?;
    let active = taken(running.active.try_lock())?;
    Ok(amounts(active.spent.unwrap_or(active.session.spent())))
}
fn amounts(spent: Spent) -> Value {
    let work = |work: Work| json!({"operations": work.operations, "reads": work.reads, "bytes": work.bytes});
    json!({
        "logical": work(spent.logical),
        "physical": work(spent.physical),
        "invalidated": spent.invalidated,
        "undone": spent.undone,
    })
}
/// Compute at another time or within other bounds from the next call on.
pub(crate) fn configure(request: &Value) -> Result<Value> {
    let running = find(request)?;
    let session = &mut taken(running.active.try_lock())?.session;
    let changed: Options = bounds::changed(request, session.options())?;
    session.change_options(|options| *options = changed);
    Ok(Value::Null)
}
/// Where the waiting of an operation starts, as ticks and occurrences.
pub(crate) fn blockers(request: &Value) -> Result<Value> {
    let (tick, node) = (count(request, "tick")?, count(request, "node")?);
    let running = find(request)?;
    let active = taken(running.active.try_lock())?;
    let store = running.shelf.read()?;
    let graph = Graph::open(&store, active.session.revision())?;
    let blockers = active.session.blockers(&graph, tick, node)?;
    Ok(places(blockers))
}
fn places(places: impl IntoIterator<Item = (u64, Id)>) -> Value {
    places.into_iter().map(|place| json!(place)).collect()
}
/// At which ticks a value was put in place of the result of these occurrences.
pub(crate) fn replaced(request: &Value) -> Result<Value> {
    let nodes = ids(request, "nodes")?;
    let running = find(request)?;
    let active = taken(running.active.try_lock())?;
    let store = running.shelf.read()?;
    let graph = Graph::open(&store, active.session.revision())?;
    let mut found = vec![];
    for tick in 0..active.session.ticks() {
        for node in &nodes {
            let basis = active.session.basis(&graph, tick, *node)?;
            if basis.is_some_and(|basis| basis.is_replaced) {
                found.push((tick, *node));
            }
        }
    }
    Ok(places(found))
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
    let nodes = ids(request, "nodes")?.into_iter();
    Ok(nodes
        .map(|node| result(&active.session, tick, node))
        .collect())
}
fn stands(status: &Status<'_, Vec<u8>>) -> Value {
    match status {
        Status::Value(value) => json!({"value": hex(value), "waits": null}),
        Status::Pending(waits) => {
            json!({"value": null, "waits": waits.iter().map(named).collect::<Vec<_>>()})
        }
    }
}
/// Null if none is known.
fn result(session: &Session<Hosted>, tick: u64, node: Id) -> Value {
    let Some(status) = session.status(tick, node) else {
        return Value::Null;
    };
    let mut result = stands(&status);
    result["cause"] = session.cause(tick, node).map(|pin| hex(&pin)).into();
    result["provenance"] = session.provenance(tick, node).map(|pin| hex(&pin)).into();
    result
}
pub(crate) fn save(request: &Value) -> Result<Value> {
    let (path, name) = (located(request)?, text(request, "name")?);
    let capacity = bounds::capacity(request)?;
    let running = find(request)?;
    let active = &mut *taken(running.active.try_lock())?;
    // A file that was moved or deleted meanwhile is opened anew, and so is one that
    // refused the last save.
    let held = active.archive.take().filter(|kept| {
        (&kept.path, kept.capacity) == (&path, capacity) && path.try_exists().unwrap_or(false)
    });
    let kept = match held {
        Some(kept) => kept,
        None => Kept::open(path.clone(), capacity)?,
    };
    kept.archive.save(name, &active.session)?;
    active.archive = Some(kept);
    // Noted here, because the caller can be interrupted before it notes anything.
    if let Some(digest) = digest(&path, name)? {
        active.saved.insert((path, name.into()), digest);
    }
    Ok(Value::Null)
}
/// The digest of all that is saved under a name, or null. It is another one once
/// something else was saved there. With a session, that of what this session
/// saved there last, or null if it did not.
pub(crate) fn saved(request: &Value) -> Result<Value> {
    let (path, name) = (located(request)?, text(request, "name")?);
    let found = match request["session"] {
        Value::Null => digest(&path, name)?,
        _ => {
            let running = find(request)?;
            let active = taken(running.active.try_lock())?;
            active.saved.get(&(path, name.into())).copied()
        }
    };
    Ok(found.map(|digest| hex(&digest)).into())
}
/// The archive has no request for this, so it is read from its table. A save
/// cannot be made to depend on it: somebody may save in between.
fn digest(path: &Path, name: &str) -> Result<Option<Pin>> {
    if !path.try_exists().map_err(Failure::Io)? {
        return Ok(None);
    }
    let path = path.canonicalize().map_err(Failure::Io)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let digest = Connection::open_with_flags(path, flags).and_then(|db| {
        db.busy_timeout(PATIENCE)?;
        db.query_row(SAVED, [name], |row| row.get(0)).optional()
    });
    Ok(digest.map_err(Failure::Database)?)
}
/// End the change that is running. Without one this does nothing.
pub(crate) fn stop(request: &Value) -> Result<Value> {
    find(request)?.stop.store(true, Relaxed);
    Ok(Value::Null)
}
pub(crate) fn is_stopped(request: &Value) -> Result<Value> {
    Ok(find(request)?.stop.load(Relaxed).into())
}
