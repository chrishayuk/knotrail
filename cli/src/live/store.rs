//! A live graph on disk. Each command is one process: it resumes, changes
//! something and saves.
use super::{
    comparison,
    formula::{is_input, name, Bits, Formulas},
    plan, told,
    view::View,
};
use crate::{checked, hex, Result};
use knotrail::{
    compute::{
        Archive, Budget, Evaluation, Evolution, Evolved, Options, Outcome, Refusal, Spent, Work,
    },
    ordered2::{commit, Commit, Durability, Graph, Occurrence, Repository, Store, Verify},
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
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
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
    pub(super) store: Store<'static>,
    archive: Arc<Archive<Bits>>,
    pub(super) evolution: Evolution<Formulas>,
    /// Held so that no other command can save in between.
    _lock: Connection,
}
fn lock(dir: &Path) -> Result<Connection> {
    // A path that begins with `file:` would be read as a URI.
    let file = Path::new(".").join(dir).join(files::LOCK);
    let lock = checked(Connection::open(file))?;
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
    let file = dir.join(files::GRAPH);
    let graphs = match file.exists() {
        true => Repository::open(&file, Durability::Device),
        false => Repository::create(&file, Durability::Device),
    };
    let mut graphs = checked(graphs)?;
    let known = checked(graphs.branches())?;
    if !known.iter().any(|(_, pin)| *pin == graph.pin()) {
        checked(graphs.publish(&hex(graph.pin()), graph, &[]))?;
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
        fs::create_dir(dir).map_err(|e| format!("{} cannot be made: {e}", dir.display()))?;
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
    /// Whether a graph was created in this directory.
    pub fn is_at(dir: &Path) -> bool {
        dir.join(files::SESSION).is_file()
    }
    /// Continue where the last command stopped.
    pub fn resume(dir: &Path) -> Result<Self> {
        if !Self::is_at(dir) {
            return Err("this is not a live graph, or creating it was interrupted".into());
        }
        let lock = lock(dir)?;
        let graphs = checked(Repository::open(
            &dir.join(files::GRAPH),
            Durability::Device,
        ))?;
        let mut store = checked(graphs.load(Verify::Now))?;
        let archive = archive(dir)?;
        let resumed = archive.resume_evolution(SAVED, Formulas, &mut store, LIMITS);
        let (mut evolution, _) = checked(resumed)?.ok_or("nothing was saved here")?;
        told(evolution.settle(&store))?;
        evolution.change_options(|o| o.evaluation = Evaluation::Eager);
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
        self.evolution.change_options(|o| {
            o.budget = Budget {
                logical,
                ..Budget::UNLIMITED
            }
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
    /// Work everything out again from the same observations on another plan.
    fn follow(&mut self, plan: &[u8]) -> Result<Evolved> {
        let first = checked(prepare(plan)?.admit(&mut self.store))?;
        self.keeps_inputs(&checked(Graph::open(&self.store, first))?)?;
        let followed = self.evolution.rebase(&mut self.store, first);
        followed.or_else(|refusal| match refusal {
            Refusal::Stranded(_) => Err(
                "the plan lacks an operation that was observed, corrected or withdrawn. Keep \
                 the operation, or take that back first"
                    .into(),
            ),
            other => told(Err(other)),
        })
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
        self.finish(&[evolved], 0)
    }
    /// Observations name an input by its ID. They must not end up at another
    /// one, or at an operation that ignores them. An input that is gone is
    /// refused later, if it was ever observed.
    fn keeps_inputs(&self, next: &Graph<'_>) -> Result<()> {
        let nodes = checked(self.view().tip()?.nodes())?;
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
        let checked = told(self.evolution.check(&self.store, 0..ticks))?;
        let places = checked.mismatches.iter().map(|m| {
            // The difference may have begun in an input that was not checked.
            let is_certain = m.unchecked.is_empty();
            json!({"tick": m.tick, "id": m.node.to_string(), "is_certain": is_certain})
        });
        Ok(json!({
            "ticks": ticks,
            "mismatches": places.collect::<Vec<_>>(),
            "compared": checked.compared,
            "not_compared": checked.not_compared,
            "spent": spent(&self.evolution.session().spent()),
        }))
    }
    /// Save first, so that whatever is reported is also kept.
    pub(super) fn finish(&self, steps: &[Evolved], changed: u64) -> Result<Value> {
        self.save()?;
        let mut status = self.status(None)?;
        status["changed_tick"] = json!(changed);
        status["ran"] = those(steps, |o| matches!(o, Outcome::Ran(_)));
        status["kept_with_new_provenance"] = those(steps, |o| {
            matches!(o, Outcome::NewProvenance(_) | Outcome::Unread(_))
        });
        status["spent"] = spent(&self.evolution.session().spent());
        status["graphs_derived"] =
            json!(steps.iter().map(|step| step.commits.len()).sum::<usize>());
        Ok(status)
    }
    pub(super) fn view(&self) -> View<'_> {
        View {
            session: self.evolution.session(),
            store: &self.store,
        }
    }
    /// Every operation at a tick, or at the last one: what it reads there, and
    /// either its value or where its waiting starts.
    pub fn status(&self, tick: Option<u64>) -> Result<Value> {
        self.view().status(tick)
    }
}
fn those(steps: &[Evolved], is_meant: fn(&Outcome) -> bool) -> Value {
    let events = steps.iter().flat_map(|step| step.trace.events());
    let events = events.filter(|(_, _, outcome)| is_meant(outcome));
    let each = events.map(|(tick, id, _)| json!({"tick": tick, "id": id.to_string()}));
    each.collect()
}
