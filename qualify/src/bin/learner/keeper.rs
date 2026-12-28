//! A learner between two processes: open, go on, save what is new.
use super::{
    death, feed,
    graph::{inputs, sensors},
    operations::{Bytes, Rules, Value, LEARNER, MODEL, TERMS, TRUTH},
};
use knotrail::{
    compute::{Evaluation, Evolution, Options, Session, Sessions},
    ordered2::{Commit, Durability, Graph, Repository, Store},
    Id, Pin,
};
use knotrail_qualify::Outcome;
use std::{fs, path::Path, sync::Arc, time::Instant};

pub const GRAPH: &str = "graph";
/// Bytes of results that the repository may keep.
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
    /// Segments of the learned commits.
    pub commits: u64,
}
/// Put the first graph into a new repository.
pub fn create(directory: &Path, course: &str, first: &Commit) -> Outcome<()> {
    let mut repository = Repository::create(&directory.join(GRAPH), Durability::Device)?;
    repository.publish_packed(course, first, &[])?;
    Ok(())
}
/// One course of learning. Its evidence, results and graphs are in the
/// repository under its name, and its last graph is on the branch of that name.
pub struct Keeper {
    pub name: String,
    pub repository: Repository,
    sessions: Arc<Sessions<Bytes>>,
    pub store: Store<'static>,
    pub evolution: Evolution<Rules>,
    sensors: Vec<Id>,
    /// Sizes of the graphs learned since the last save.
    unsaved: Vec<u64>,
}
fn sizes(commits: &[Commit]) -> impl Iterator<Item = u64> + '_ {
    commits.iter().map(|c| c.segment().bytes().len() as u64)
}
impl Keeper {
    pub fn open(directory: &Path, name: &str) -> Outcome<Self> {
        let start = Instant::now();
        let mut repository = Repository::open(&directory.join(GRAPH), Durability::Device)?;
        // The pack is checked where it is read.
        let mut store = repository.load_mapped(fs::read)?;
        let loaded = start.elapsed();
        let head = repository.head(name)?;
        let sessions = Arc::new(Sessions::of(&mut repository, Bytes, CAPACITY)?);
        let saved = sessions.open_evolution(&repository, name, Rules, &mut store, OPTIONS)?;
        let evolution = match saved {
            Some(evolution) => evolution,
            None => {
                let first = Graph::open(&store, head.ok_or("there is no such course")?)?;
                Evolution::new(Rules, &first, OPTIONS)?
            }
        };
        let session = evolution.session();
        let ran = session.spent().physical.operations;
        if ran > 0 {
            return Err(format!("{ran} operations ran again").into());
        }
        if head != Some(session.revision()) {
            return Err("the branch does not end where the course does".into());
        }
        let sensors = sensors(&Graph::open(&store, revision(session, 0))?)?;
        println!("opened {name} {}", session.ticks());
        eprintln!(
            "open_ms={:.1} of which load_ms={:.1}",
            start.elapsed().as_secs_f64() * 1e3,
            loaded.as_secs_f64() * 1e3,
        );
        Ok(Self {
            name: name.into(),
            repository,
            sessions,
            store,
            evolution,
            sensors,
            unsaved: vec![],
        })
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
        let observed = self.observed(self.ticks());
        let evolved = self.evolution.observe(&mut self.store, observed)?;
        self.unsaved.extend(sizes(&evolved.commits));
        Ok(())
    }
    /// What arrives at a tick.
    fn observed(&self, tick: u64) -> Vec<(Id, Value)> {
        let readings = self.sensors.iter().copied().zip(feed::readings(tick));
        let observed = readings.chain([(TRUTH, feed::truth(tick))]);
        let observed = observed.map(|(id, value)| (id, Value::Number(value)));
        observed.collect()
    }
    /// Replace something at the tick just computed.
    pub fn correct_last(&mut self, node: Id, value: Value) -> Outcome<()> {
        let (store, tick) = (&mut self.store, self.evolution.session().ticks() - 1);
        let evolved = self.evolution.intervene(store, tick, node, Some(value))?;
        if !evolved.commits.is_empty() {
            self.unsaved.pop();
            self.unsaved.extend(sizes(&evolved.commits));
        }
        Ok(())
    }
    /// Save what is new, the evidence, the results, the graphs and the branch in
    /// one transaction.
    pub fn save(&mut self) -> Outcome<Save> {
        let ticks = self.ticks();
        println!("saving {ticks}");
        let start = Instant::now();
        let (repository, name) = (&mut self.repository, self.name.as_str());
        let (sessions, evolution) = (&self.sessions, &mut self.evolution);
        death::while_saving(|| {
            sessions.save_evolution_on(repository, name, Some(name), evolution)
        })?;
        let written = self.sessions.written();
        let graphs = self.unsaved.len();
        let save = Save {
            millis: start.elapsed().as_secs_f64() * 1e3,
            results: written.bytes,
            commits: self.unsaved.drain(..).sum(),
        };
        println!(
            "saved {ticks} new entries={} results={} bytes={} graphs={graphs} graph_bytes={}",
            written.entries, written.results, save.results, save.commits
        );
        Ok(save)
    }
    /// Keep this course under another name as well, with one thing replaced in its
    /// past if that is given. A saved session has one name, so another evolution
    /// learns it again from the first graph.
    pub fn save_as(&mut self, name: &str, replaced: Option<(u64, Id, Value)>) -> Outcome<()> {
        let first = Graph::open(&self.store, revision(self.session(), 0))?;
        let mut other = Evolution::new(Rules, &first, OPTIONS)?;
        for tick in 0..self.ticks() {
            let observed = self.observed(tick);
            other.observe(&mut self.store, observed)?;
        }
        if let Some((tick, node, value)) = replaced {
            other.intervene(&mut self.store, tick, node, Some(value))?;
        }
        if !line(other.session()).eq(line(self.session())) {
            return Err("learning it again gave other graphs".into());
        }
        let (sessions, repository) = (&self.sessions, &mut self.repository);
        Ok(sessions.save_evolution_on(repository, name, Some(name), &mut other)?)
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
    /// Ask for what the learner needs at every tick. Nothing may run for it.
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
/// The graph of every tick and the one learned last.
pub fn line(session: &Learned) -> impl Iterator<Item = Pin> + '_ {
    (0..=session.ticks()).map(|ticks| revision(session, ticks))
}
/// Print the last tick at which a course has the graph that another one has.
pub fn print_branch(course: &str, ours: &[Pin], theirs: &[Pin]) {
    let shared = ours.iter().zip(theirs).take_while(|(a, b)| a == b).count();
    println!("branched {course} at {}", shared.saturating_sub(1));
}
/// Print every tick and graph that a session has.
pub fn print_all(course: &str, session: &Learned, store: &Store<'_>) -> Outcome<()> {
    for tick in 0..session.ticks() {
        print_graph(course, store, revision(session, tick), tick)?;
        print_step(course, session, tick)?;
    }
    print_graph(course, store, session.revision(), session.ticks())
}
