//! A live graph on disk. Each command is one process: it resumes, changes
//! something and saves.
use super::{
    comparison,
    formula::{is_input, name, Bits, Formulas, Role},
    plan,
};
use crate::{checked, hex, Result};
use knotrail::{
    compute::{
        Archive, Budget, Evaluation, Evolution, Evolved, Limits, Outcome, Spent, Status, Trace,
        Work,
    },
    ordered2::{commit, Commit, Graph, Occurrence, Repository, Store, Verify},
    snapshot::Id,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Arc};

mod files {
    pub const GRAPH: &str = "graph.db";
    pub const SESSION: &str = "session.db";
    pub const LOCK: &str = "lock.db";
}
/// SQLite drops this when the process ends, however it ends.
const TAKE_LOCK: &str = "BEGIN EXCLUSIVE";
const SAVED: &str = "live";
/// Encoded results kept to avoid running operations again.
const CACHE: u64 = 64 << 20;
const LIMITS: Limits = Limits {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
};

fn work(work: &Work) -> Value {
    json!({"operations": work.operations, "reads": work.reads, "edits": work.edits})
}
fn spent(spent: &Spent) -> Value {
    json!({
        "logical": work(&spent.logical),
        "physical": work(&spent.physical),
        "invalidated": spent.invalidated,
    })
}
pub struct Live {
    store: Store<'static>,
    archive: Arc<Archive<Bits>>,
    evolution: Evolution<Formulas>,
    /// Held so that no other command can save in between.
    _lock: Connection,
}
fn lock(dir: &Path) -> Result<Connection> {
    let lock = checked(Connection::open(dir.join(files::LOCK)))?;
    lock.execute_batch(TAKE_LOCK)
        .map_err(|e| format!("another command is using this graph: {e}"))?;
    Ok(lock)
}
/// The graph of a plan, complete in itself. A commit prepared on the store of a
/// session would leave out whatever that session holds in memory only.
fn prepare(plan: &[u8]) -> Result<Commit> {
    checked(commit(&Store::new(), &[], &plan::edits(plan)?))
}
/// Make the graph of a plan durable. The same plan always gives the same
/// commit, so each has a branch of its own, named after it. One that no session
/// follows, because the process ended too early, does no harm.
fn publish(dir: &Path, graph: &Commit) -> Result<()> {
    let mut graphs = checked(Repository::open(&dir.join(files::GRAPH)))?;
    let known = checked(graphs.branches())?;
    if !known.iter().any(|(_, pin)| *pin == graph.pin()) {
        checked(graphs.publish(&hex(graph.pin()), graph))?;
    }
    Ok(())
}
fn archive(dir: &Path) -> Result<Arc<Archive<Bits>>> {
    let archive = Archive::open(&dir.join(files::SESSION), Bits, CACHE);
    Ok(Arc::new(checked(archive)?))
}
impl Live {
    /// Create a graph in a new directory, before its first tick.
    pub fn start(dir: &Path, plan: &[u8]) -> Result<Self> {
        // A wrong plan must not leave a directory behind.
        let first = prepare(plan)?;
        checked(fs::create_dir(dir))?;
        let lock = lock(dir)?;
        publish(dir, &first)?;
        let mut store = Store::new();
        let first = checked(first.admit(&mut store))?;
        let graph = checked(Graph::open(&store, first))?;
        let evolution = checked(Evolution::new(Formulas, &graph, LIMITS))?;
        let live = Self {
            archive: archive(dir)?,
            store,
            evolution,
            _lock: lock,
        };
        live.save()?;
        Ok(live)
    }
    /// Continue where the last command stopped.
    pub fn resume(dir: &Path) -> Result<Self> {
        if !dir.join(files::SESSION).is_file() {
            return Err("this is not a live graph, or creating it was interrupted".into());
        }
        let lock = lock(dir)?;
        let graphs = checked(Repository::open(&dir.join(files::GRAPH)))?;
        let mut store = checked(graphs.load(Verify::Now))?;
        let archive = archive(dir)?;
        let resumed = archive.resume_evolution(SAVED, Formulas, &mut store, LIMITS);
        let (mut evolution, _) = checked(resumed)?.ok_or("nothing was saved here")?;
        checked(evolution.settle(&store))?;
        evolution.set_evaluation(Evaluation::Eager);
        Ok(Self {
            store,
            archive,
            evolution,
            _lock: lock,
        })
    }
    /// Bound the operations that each later change may take.
    pub fn allow(&mut self, operations: u64) {
        let logical = Work {
            operations,
            ..Work::UNLIMITED
        };
        self.evolution.set_budget(Budget {
            logical,
            ..Budget::UNLIMITED
        });
    }
    fn save(&self) -> Result<()> {
        checked(self.archive.save_evolution(SAVED, &self.evolution))
    }
    pub(super) fn evolution(&self) -> &Evolution<Formulas> {
        &self.evolution
    }
    /// The graph as it was before the first tick.
    pub(super) fn first(&self) -> Result<Graph<'_>> {
        let session = self.evolution.session();
        let first = session.revision_at(0).unwrap_or(session.revision());
        checked(Graph::open(&self.store, first))
    }
    pub(super) fn tip(&self) -> Result<Graph<'_>> {
        checked(Graph::open(
            &self.store,
            self.evolution.session().revision(),
        ))
    }
    /// Find an operation by its ID or its name.
    fn find(&self, text: &str) -> Result<Occurrence<'_>> {
        let nodes = checked(self.tip()?.nodes())?;
        let id = text.parse::<Id>().ok();
        let is_meant = |node: &Occurrence<'_>| match id {
            Some(id) => node.id == id,
            None => name(node) == text,
        };
        let found = nodes.into_iter().find(is_meant);
        found.ok_or_else(|| format!("there is no operation {text}"))
    }
    /// Run the next tick with new values for some inputs.
    pub fn observe(&mut self, values: &[&str]) -> Result<Value> {
        let mut observed = std::collections::BTreeMap::new();
        for value in values {
            let (input, value) = value
                .split_once(plan::ASSIGN)
                .ok_or_else(|| format!("expected NAME=VALUE, not {value}"))?;
            let node = self.find(input)?;
            if !is_input(&node) {
                return Err(format!(
                    "{input} is not an input. Use correct to replace it"
                ));
            }
            if observed.insert(node.id, number(value)?).is_some() {
                return Err(format!("{input} has two values"));
            }
        }
        let evolved = checked(self.evolution.observe(&mut self.store, observed))?;
        self.finish(evolved, self.evolution.session().ticks() - 1)
    }
    /// Work everything out again from the same observations on another plan.
    fn follow(&mut self, plan: &[u8]) -> Result<Evolved> {
        let first = checked(prepare(plan)?.admit(&mut self.store))?;
        self.keeps_inputs(&checked(Graph::open(&self.store, first))?)?;
        checked(self.evolution.rebase(&mut self.store, first))
    }
    /// What following another plan would change. Nothing is saved.
    pub fn compare(mut self, plan: &[u8]) -> Result<Value> {
        let before = comparison::Results::of(&self)?;
        self.follow(plan)?;
        let after = comparison::Results::of(&self)?;
        let mut report = before.compare(&after);
        report["spent"] = spent(&self.evolution.session().spent());
        Ok(report)
    }
    /// Follow another plan from the first tick on.
    pub fn revise(&mut self, dir: &Path, plan: &[u8]) -> Result<Value> {
        let evolved = self.follow(plan)?;
        // Only now, so that a refusal changes nothing on disk.
        publish(dir, &prepare(plan)?)?;
        self.finish(evolved, 0)
    }
    /// Observations name an input by its ID. They must not end up at another
    /// one, or at an operation that ignores them. An input that is gone is
    /// refused later, if it was ever observed.
    fn keeps_inputs(&self, next: &Graph<'_>) -> Result<()> {
        let nodes = checked(self.tip()?.nodes())?;
        for input in nodes.iter().filter(|node| is_input(node)) {
            let is_kept = |node: Occurrence<'_>| is_input(&node) && name(&node) == name(input);
            if !next.get(input.id).map_or(true, is_kept) {
                return Err(format!(
                    "{} has ID {}, which must stay an input of that name",
                    name(input),
                    input.id
                ));
            }
        }
        Ok(())
    }
    /// Compare every result with a run from nothing. Nothing is saved.
    pub fn check(&mut self) -> Result<Value> {
        let ticks = self.evolution.session().ticks();
        let found = checked(self.evolution.check(&self.store, 0..ticks))?;
        let places = found.iter().map(|m| {
            // The difference may have begun in an input that was not checked.
            let is_certain = m.unchecked.is_empty();
            json!({"tick": m.tick, "id": m.node.to_string(), "is_certain": is_certain})
        });
        Ok(json!({
            "ticks": ticks,
            "mismatches": places.collect::<Vec<_>>(),
            "spent": spent(&self.evolution.session().spent()),
        }))
    }
    /// Replace a result at a tick, or go back to the original one.
    pub fn correct(&mut self, tick: u64, node: &str, value: Option<&str>) -> Result<Value> {
        let node = self.find(node)?.id;
        let value = value.map(number).transpose()?;
        let evolved = self.evolution.intervene(&mut self.store, tick, node, value);
        self.finish(checked(evolved)?, tick)
    }
    /// Let an observation stop counting.
    pub fn withdraw(&mut self, tick: u64, node: &str) -> Result<Value> {
        let node = self.find(node)?.id;
        let evolved = self.evolution.withdraw(&mut self.store, tick, node);
        self.finish(checked(evolved)?, tick)
    }
    /// Let a withdrawn observation count again.
    pub fn reinstate(&mut self, tick: u64, node: &str) -> Result<Value> {
        let node = self.find(node)?.id;
        let evolved = self.evolution.reinstate(&mut self.store, tick, node);
        self.finish(checked(evolved)?, tick)
    }
    /// Save first, so that whatever is reported is also kept.
    fn finish(&self, evolved: Evolved, changed: u64) -> Result<Value> {
        self.save()?;
        let mut status = self.status(None)?;
        status["changed_tick"] = json!(changed);
        status["ran"] = those(&evolved.trace, |o| matches!(o, Outcome::Ran(_)));
        status["kept_with_new_provenance"] = those(&evolved.trace, |o| {
            matches!(o, Outcome::NewProvenance(_) | Outcome::Unread(_))
        });
        status["spent"] = spent(&self.evolution.session().spent());
        status["graphs_derived"] = json!(evolved.commits.len());
        Ok(status)
    }
    /// Every operation at a tick, or at the last one: what it reads there, and
    /// either its value or where its waiting starts.
    pub fn status(&self, tick: Option<u64>) -> Result<Value> {
        let session = self.evolution.session();
        let tick = tick.or(session.ticks().checked_sub(1));
        if tick.is_some_and(|tick| tick >= session.ticks()) {
            return Err(format!("there are only {} ticks", session.ticks()));
        }
        let tip = self.tip()?;
        let revision = tick.and_then(|tick| session.revision_at(tick));
        let revision = revision.unwrap_or(session.revision());
        let graph = checked(Graph::open(&self.store, revision))?;
        let mut operations = vec![];
        for node in checked(graph.nodes())? {
            let row = checked(graph.row(node.id))?;
            let today = row.uses().iter();
            let today = today.filter(|edge| Role::of(edge) != Some(Role::Yesterday));
            let reads: Vec<_> = today.map(|edge| edge.target.to_string()).collect();
            let mut entry = json!({"id": node.id.to_string(), "name": name(&node), "reads": reads});
            if is_input(&node) {
                entry["is_input"] = json!(true);
            }
            match tick.and_then(|tick| Some((tick, session.status(tick, node.id)?))) {
                Some((_, Status::Value(value))) => entry["value"] = json!(value),
                Some((tick, Status::Pending(_))) => {
                    let mut waits = vec![];
                    for (tick, id) in checked(session.blockers(&tip, tick, node.id))? {
                        let name = name(&checked(graph.get(id))?);
                        waits.push(json!({"tick": tick, "id": id.to_string(), "name": name}));
                    }
                    entry["waits_for"] = json!(waits);
                }
                None => {}
            }
            operations.push(entry);
        }
        Ok(json!({
            "tick": tick,
            "ticks": session.ticks(),
            "root": hex(revision),
            "operations": operations,
        }))
    }
}
fn those(trace: &Trace, is_meant: fn(&Outcome) -> bool) -> Value {
    let events = trace.events().filter(|(_, _, outcome)| is_meant(outcome));
    let each = events.map(|(tick, id, _)| json!({"tick": tick, "id": id.to_string()}));
    each.collect()
}
fn number(text: &str) -> Result<f64> {
    let value = text.parse::<f64>().ok().filter(|value| value.is_finite());
    value.ok_or_else(|| format!("expected a number, not {text}"))
}
