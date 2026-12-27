//! One line of learning between two processes: open, go on, save what is new.
//! The evidence and results are in an archive, the graphs in a repository.
use super::{
    death,
    plan::Plan,
    rules::{self, encoded, Rows, Rules},
    Outcome,
};
use knotrail::{
    compute::{Archive, Evolution, Options, Session, Trace},
    ordered2::{Commit, Durability, Failure, Graph, Repository, Store, Verify},
    Error, Pin,
};
use std::{path::Path, sync::Arc, time::Instant};

const GRAPHS: &str = "graphs";
const RESULTS: &str = "results";
/// Bytes of results that the archive may keep.
const CAPACITY: u64 = 1 << 32;

pub type Learned = Session<Rules>;

pub fn create(directory: &Path, course: &str, first: &Commit) -> Outcome<()> {
    let mut repository = Repository::create(&directory.join(GRAPHS), Durability::Device)?;
    repository.publish_packed(course, first, &[])?;
    Ok(())
}
/// What one save took and wrote.
pub struct Save {
    pub millis: f64,
    pub results: u64,
    /// Encoded evidence and results.
    pub bytes: u64,
    pub graph_bytes: u64,
}
pub struct Keeper {
    name: String,
    repository: Repository,
    archive: Arc<Archive<Rows>>,
    pub store: Store<'static>,
    pub evolution: Evolution<Rules>,
    /// Learned since the last save.
    unpublished: Vec<Commit>,
}
/// The graph that a tick ran on, or the last one learned.
pub fn revision(session: &Learned, ticks: u64) -> Pin {
    session.revision_at(ticks).unwrap_or(session.revision())
}
/// Give a course that so far is only evidence a branch. It starts at the last
/// of its graphs that another course published.
fn start_branch(
    repository: &mut Repository,
    name: &str,
    session: &Learned,
    store: &Store<'_>,
) -> Outcome<Pin> {
    for ticks in (0..=session.ticks()).rev() {
        match repository.branch_at(name, revision(session, ticks), store) {
            Ok(start) => {
                println!("branched {name} {ticks}");
                return Ok(start);
            }
            Err(Failure::Graph(Error::Missing)) => {}
            Err(failure) => return Err(failure.into()),
        }
    }
    Err("no graph of this course was ever published".into())
}
impl Keeper {
    /// Nothing may run for this. Results come from the archive when they are
    /// asked for.
    pub fn open(directory: &Path, name: &str, rules: Rules) -> Outcome<Self> {
        let start = Instant::now();
        let mut repository = Repository::open(&directory.join(GRAPHS), Durability::Device)?;
        let mut store = repository.load(Verify::Now)?;
        let head = repository.head(name)?;
        let archive = Arc::new(Archive::open(&directory.join(RESULTS), Rows, CAPACITY)?);
        let since = rules::ran();
        let resumed =
            archive.resume_evolution(name, rules.clone(), &mut store, Options::DEFAULT)?;
        let (evolution, mut commits) = match resumed {
            Some((evolution, evolved)) => {
                nothing_ran_since(&evolved.trace, since)?;
                (evolution, evolved.commits)
            }
            None => {
                let first = Graph::open(&store, head.ok_or("there is no such course")?)?;
                (Evolution::new(rules, &first, Options::DEFAULT)?, vec![])
            }
        };
        let session = evolution.session();
        // The evidence is saved first, so it is never behind the graphs.
        let head = match head {
            Some(head) => head,
            None => start_branch(&mut repository, name, session, &store)?,
        };
        let unpublished = if head == revision(session, 0) {
            commits
        } else {
            let last = commits.iter().position(|commit| commit.pin() == head);
            commits.split_off(last.ok_or("a graph without evidence")? + 1)
        };
        let ticks = session.ticks();
        println!("opened {name} {ticks} {}", unpublished.len());
        let mut keeper = Self {
            name: name.into(),
            repository,
            archive,
            store,
            evolution,
            unpublished,
        };
        println!("open_ms {:.1}", millis(start));
        keeper.publish()?;
        Ok(keeper)
    }
    /// Read every result there is. All of them must have been saved.
    pub fn recall(&mut self) -> Outcome<()> {
        let (start, since) = (Instant::now(), rules::ran());
        nothing_ran_since(&self.evolution.settle(&self.store)?, since)?;
        println!("recall_ms {:.1}", millis(start));
        Ok(())
    }
    pub fn session(&self) -> &Learned {
        self.evolution.session()
    }
    pub fn ticks(&self) -> u64 {
        self.session().ticks()
    }
    /// Read the next token, and learn from what had been predicted.
    pub fn step(&mut self, token: usize) -> Outcome<()> {
        let observed = [(Plan::TOKEN, vec![token as f32])];
        let evolved = self.evolution.observe(&mut self.store, observed)?;
        self.unpublished.extend(evolved.commits);
        Ok(())
    }
    /// Save what is new, first the evidence and then the graphs. If this ends
    /// in between, the next process publishes the rest.
    pub fn save(&mut self) -> Outcome<Save> {
        let ticks = self.ticks();
        println!("saving {ticks}");
        let (start, before) = (Instant::now(), encoded());
        death::while_saving(|| self.archive.save_evolution(&self.name, &self.evolution))?;
        println!("evidence {ticks}");
        let graphs = self.unpublished.len();
        let segments = self
            .unpublished
            .iter()
            .map(|c| c.segment().bytes().len() as u64);
        let graph_bytes = segments.sum();
        self.publish()?;
        let (written, encoded) = (self.archive.written(), encoded() - before);
        println!(
            "saved {ticks} {} {} {graphs} {encoded}",
            written.ticks, written.results
        );
        Ok(Save {
            millis: millis(start),
            results: written.results,
            bytes: written.bytes,
            graph_bytes,
        })
    }
    fn publish(&mut self) -> Outcome<()> {
        for commit in self.unpublished.drain(..) {
            self.repository.publish(&self.name, &commit, &[])?;
            death::GRAPH.pass();
        }
        Ok(())
    }
    /// Save a course under a new name. It gets a branch once it is opened.
    pub fn save_as(&self, name: &str, evolution: &Evolution<Rules>) -> Outcome<()> {
        Ok(self.archive.save_evolution(name, evolution)?)
    }
    /// Every graph on the branch, oldest first, found through its parents.
    pub fn published(&self) -> Outcome<Vec<Pin>> {
        let mut at = self.repository.head(&self.name)?;
        let mut found = vec![];
        while let Some(revision) = at {
            found.push(revision);
            at = Graph::open(&self.store, revision)?
                .parents()?
                .first()
                .copied();
        }
        found.reverse();
        Ok(found)
    }
}
pub fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}
pub fn nothing_ran(trace: &Trace) -> Outcome<()> {
    match trace.ran() {
        0 => Ok(()),
        ran => Err(format!("{ran} operations ran again").into()),
    }
}
/// The same, and by the operations' own count since then too. The trace is
/// the engine's word about itself.
pub fn nothing_ran_since(trace: &Trace, since: u64) -> Outcome<()> {
    nothing_ran(trace)?;
    match rules::ran() - since {
        0 => Ok(()),
        ran => Err(format!("{ran} operations ran again, which the engine does not say").into()),
    }
}
