//! A live graph on disk. Each command is one process: it resumes, changes
//! something and saves.
use super::{
    formula::{is_input, name, Bits, Formulas, Role},
    plan,
};
use crate::{checked, hex, Result};
use knotrail::{
    compute::{Archive, Budget, Evaluation, Evolution, Evolved, Limits, Status, Trace, Work},
    ordered2::{commit, Graph, Occurrence, Repository, Store, Verify},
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
const BRANCH: &str = "main";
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
fn archive(dir: &Path) -> Result<Arc<Archive<Bits>>> {
    let archive = Archive::open(&dir.join(files::SESSION), Bits, CACHE);
    Ok(Arc::new(checked(archive)?))
}
impl Live {
    /// Create a graph in a new directory, before its first tick.
    pub fn start(dir: &Path, plan: &[u8]) -> Result<Self> {
        let edits = plan::edits(plan)?;
        checked(fs::create_dir(dir))?;
        let lock = lock(dir)?;
        let mut store = Store::new();
        let first = checked(commit(&store, &[], &edits))?;
        let mut graphs = checked(Repository::open(&dir.join(files::GRAPH)))?;
        checked(graphs.publish(BRANCH, &first))?;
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
    fn tip(&self) -> Result<Graph<'_>> {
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
        status["ran"] = ran(&evolved.trace);
        let spent = self.evolution.session().spent();
        status["spent"] = json!({
            "logical": work(&spent.logical),
            "physical": work(&spent.physical),
        });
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
fn ran(trace: &Trace) -> Value {
    let each = trace.costs();
    each.map(|(tick, id, _)| json!({"tick": tick, "id": id.to_string()}))
        .collect()
}
fn number(text: &str) -> Result<f64> {
    let value = text.parse::<f64>().ok().filter(|value| value.is_finite());
    value.ok_or_else(|| format!("expected a number, not {text}"))
}
