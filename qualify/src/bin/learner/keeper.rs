//! A learner between two processes: open, go on, save what is new.
use super::{
    death, feed,
    graph::{inputs, sensors},
    operations::{Bytes, Rules, Value, LEARNER, MODEL, TERMS, TRUTH},
};
use knotrail::{
    compute::{Archive, Evaluation, Evolution, Options, Session},
    ordered2::{Commit, Durability, Failure, Graph, Repository, Store},
    Error, Id, Pin,
};
use knotrail_qualify::Outcome;
use std::{fs, path::Path, sync::Arc, time::Instant};

pub const GRAPH: &str = "graph";
pub const RESULTS: &str = "results";
/// Bytes of results that the archive may keep.
const CAPACITY: u64 = 1 << 32;
/// Nothing is computed that the learner does not need.
const OPTIONS: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};

pub type Learned = Session<Rules>;

/// What one save took.
pub struct Save {
    pub millis: f64,
    /// Encoded evidence and results.
    pub results: u64,
    /// Segments of the new commits.
    pub commits: u64,
}
/// Put the first graph into a new repository.
pub fn create(directory: &Path, course: &str, first: &Commit) -> Outcome<()> {
    let mut repository = Repository::create(&directory.join(GRAPH), Durability::Device)?;
    repository.publish_packed(course, first, &[])?;
    Ok(())
}
/// One course of learning. Its evidence and results are in the archive under
/// its name, and its graphs in the repository on the branch of that name.
pub struct Keeper {
    pub name: String,
    pub repository: Repository,
    archive: Arc<Archive<Bytes>>,
    pub store: Store<'static>,
    pub evolution: Evolution<Rules>,
    sensors: Vec<Id>,
    /// Learned since the last save.
    unpublished: Vec<Commit>,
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
                println!("branched {name} at {ticks}");
                return Ok(start);
            }
            Err(Failure::Graph(Error::Missing)) => {}
            Err(failure) => return Err(failure.into()),
        }
    }
    Err("no graph of this course was ever published".into())
}
impl Keeper {
    pub fn open(directory: &Path, name: &str) -> Outcome<Self> {
        let start = Instant::now();
        let mut repository = Repository::open(&directory.join(GRAPH), Durability::Device)?;
        // The pack is checked where it is read.
        let mut store = repository.load_mapped(fs::read)?;
        let loaded = start.elapsed();
        let head = repository.head(name)?;
        let archive = Arc::new(Archive::open(&directory.join(RESULTS), Bytes, CAPACITY)?);
        let resumed = archive.resume_evolution(name, Rules, &mut store, OPTIONS)?;
        let (evolution, mut commits, ran) = match resumed {
            Some((evolution, evolved)) => (evolution, evolved.commits, evolved.trace.ran()),
            None => {
                let first = head.ok_or("there is no such course")?;
                let first = Graph::open(&store, first)?;
                (Evolution::new(Rules, &first, OPTIONS)?, vec![], 0)
            }
        };
        if ran > 0 {
            return Err(format!("{ran} operations ran again").into());
        }
        let session = evolution.session();
        let first = session.revision_at(0).unwrap_or(session.revision());
        // The evidence is saved first, so it can be ahead of the graphs. It is
        // never behind.
        let head = match head {
            Some(head) => head,
            None => start_branch(&mut repository, name, session, &store)?,
        };
        let unpublished = if head == first {
            commits
        } else {
            let last = commits.iter().position(|commit| commit.pin() == head);
            commits.split_off(last.ok_or("a graph without evidence")? + 1)
        };
        let sensors = sensors(&Graph::open(&store, first)?)?;
        let mut keeper = Self {
            name: name.into(),
            repository,
            archive,
            store,
            evolution,
            sensors,
            unpublished,
        };
        println!(
            "opened {name} {} unpublished {}",
            keeper.ticks(),
            keeper.unpublished.len()
        );
        eprintln!(
            "open_ms={:.1} of which load_ms={:.1}",
            start.elapsed().as_secs_f64() * 1e3,
            loaded.as_secs_f64() * 1e3,
        );
        keeper.publish()?;
        Ok(keeper)
    }
    pub fn session(&self) -> &Learned {
        self.evolution.session()
    }
    pub fn ticks(&self) -> u64 {
        self.session().ticks()
    }
    /// The occurrence that a change is made at.
    pub fn place(&self, what: &str) -> Outcome<Id> {
        if what == "truth" {
            return Ok(TRUTH);
        }
        let sensor = feed::NAMES.iter().position(|name| *name == what);
        Ok(TERMS + self.sensors[sensor.ok_or("no such sensor")?])
    }
    /// Ask for every result at the last tick, also those that nobody needs.
    /// Returns how many operations ran for it.
    pub fn ask_for_all(&mut self) -> Outcome<usize> {
        let mut all = vec![];
        let session = self.evolution.session();
        let Some(last) = session.ticks().checked_sub(1) else {
            return Ok(0);
        };
        let graph = Graph::open(&self.store, revision(session, last))?;
        all.extend(graph.nodes()?.iter().map(|node| node.id));
        Ok(self.evolution.demand(&self.store, last, all)?.ran())
    }
    /// Compute the next tick and learn from it.
    pub fn step(&mut self) -> Outcome<()> {
        let tick = self.ticks();
        let readings = self.sensors.iter().copied().zip(feed::readings(tick));
        let observed = readings.chain([(TRUTH, feed::truth(tick))]);
        let observed = observed.map(|(id, value)| (id, Value::Number(value)));
        let evolved = self.evolution.observe(&mut self.store, observed)?;
        self.unpublished.extend(evolved.commits);
        Ok(())
    }
    /// Replace something at the tick just computed.
    pub fn correct_last(&mut self, node: Id, value: Value) -> Outcome<()> {
        let (store, tick) = (&mut self.store, self.evolution.session().ticks() - 1);
        let evolved = self.evolution.intervene(store, tick, node, Some(value))?;
        if !evolved.commits.is_empty() {
            self.unpublished.pop();
            self.unpublished.extend(evolved.commits);
        }
        Ok(())
    }
    /// Save what is new, first the evidence and then the graphs. If this ends
    /// in between, the next process publishes the rest.
    pub fn save(&mut self) -> Outcome<Save> {
        let ticks = self.ticks();
        println!("saving {ticks}");
        let start = Instant::now();
        death::while_saving(|| self.archive.save_evolution(&self.name, &self.evolution))?;
        println!("evidence {ticks}");
        let graphs = self.unpublished.len();
        let segments = self.unpublished.iter().map(|c| c.segment().bytes().len());
        let commits = segments.sum::<usize>() as u64;
        self.publish()?;
        let written = self.archive.written();
        let save = Save {
            millis: start.elapsed().as_secs_f64() * 1e3,
            results: written.bytes,
            commits,
        };
        println!(
            "saved {ticks} new ticks={} results={} bytes={} graphs={graphs} graph_bytes={commits}",
            written.ticks, written.results, written.bytes
        );
        Ok(save)
    }
    fn publish(&mut self) -> Outcome<()> {
        for commit in self.unpublished.drain(..) {
            self.repository.publish(&self.name, &commit, &[])?;
            death::GRAPH.pass();
        }
        Ok(())
    }
    /// Save this course under another name as well. It gets a branch once it is
    /// opened.
    pub fn save_as(&self, name: &str) -> Outcome<()> {
        Ok(self.archive.save_evolution(name, &self.evolution)?)
    }
    /// Every graph on the branch, oldest first, found through its parents.
    pub fn published(&self) -> Outcome<Vec<Pin>> {
        let mut at = self.repository.head(&self.name)?;
        let mut found = vec![];
        while let Some(revision) = at {
            found.push(revision);
            let parents = Graph::open(&self.store, revision)?.parents()?;
            at = parents.first().copied();
        }
        found.reverse();
        Ok(found)
    }
    /// Results that are not in memory come from the archive.
    pub fn recall(&mut self) -> Outcome<()> {
        for tick in 0..self.ticks() {
            let wanted = [MODEL, LEARNER];
            let trace = self.evolution.demand(&self.store, tick, wanted)?;
            if trace.ran() > 0 {
                return Err(format!("tick {tick} ran again").into());
            }
        }
        Ok(())
    }
}
/// Print what one tick gave.
pub fn print_step(course: &str, session: &Learned, tick: u64) -> Outcome<()> {
    let found = [MODEL, LEARNER].map(|node| session.value(tick, node));
    let [Some(Value::Number(prediction)), Some(Value::Lesson(lesson))] = found else {
        return Err(format!("tick {tick} has no results").into());
    };
    let [prediction, error] = [*prediction, lesson.error].map(f64::to_bits);
    let in_a_row = lesson.large_in_a_row;
    println!("step {course} {tick} {prediction:016x} {error:016x} {in_a_row}");
    Ok(())
}
/// Print what the model is after so many ticks.
pub fn print_graph(course: &str, store: &Store<'_>, revision: Pin, ticks: u64) -> Outcome<()> {
    let inputs = inputs(&Graph::open(store, revision)?)?;
    println!("graph {course} {ticks} {inputs}");
    Ok(())
}
/// The graph that a tick ran on, or the last one learned.
pub fn revision(session: &Learned, ticks: u64) -> Pin {
    session.revision_at(ticks).unwrap_or(session.revision())
}
/// Print every tick and graph that a session has.
pub fn print_all(course: &str, session: &Learned, store: &Store<'_>) -> Outcome<()> {
    for tick in 0..session.ticks() {
        print_graph(course, store, revision(session, tick), tick)?;
        print_step(course, session, tick)?;
    }
    print_graph(course, store, session.revision(), session.ticks())
}
