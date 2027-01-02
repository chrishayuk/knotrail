//! One line of learning between two processes: open, go on, save what is new.
//! The evidence, the results and the graphs are in one repository.
use super::{
    death,
    plan::Plan,
    rules::{self, encoded, Rows, Rules},
    Outcome,
};
use knotrail::{
    compute::{Evolution, Options, Session, Sessions, Trace},
    ordered2::{Commit, Durability, Graph, Repository, Store, Verify},
    Pin,
};
use std::{path::Path, sync::Arc, time::Instant};

const GRAPHS: &str = "graphs";
/// Bytes of results that the repository may keep.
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
    sessions: Arc<Sessions<Rows>>,
    pub store: Store<'static>,
    pub evolution: Evolution<Rules>,
    /// Sizes of the graphs learned since the last save.
    unsaved: Vec<u64>,
}
/// The graph that a tick ran on, or the last one learned.
pub fn revision(session: &Learned, ticks: u64) -> Pin {
    session.revision_at(ticks).unwrap_or(session.revision())
}
/// The graphs of the first ticks and the one learned after them.
pub fn line(session: &Learned, ticks: u64) -> Vec<Pin> {
    (0..=ticks).map(|tick| revision(session, tick)).collect()
}
/// Print the last tick at which a course has the graph that another one has.
pub fn print_branch(course: &str, ours: &[Pin], theirs: &[Pin]) {
    let shared = ours.iter().zip(theirs).take_while(|(a, b)| a == b).count();
    println!("branched {course} {}", shared.saturating_sub(1));
}
impl Keeper {
    /// Nothing may run for this.
    pub fn open(directory: &Path, name: &str, rules: Rules) -> Outcome<Self> {
        let start = Instant::now();
        let mut repository = Repository::open(&directory.join(GRAPHS), Durability::Device)?;
        let mut store = repository.load(Verify::Now)?;
        let head = repository.head(name)?;
        let sessions = Arc::new(Sessions::of(&mut repository, Rows, CAPACITY)?);
        let since = rules::ran();
        let options = Options::DEFAULT;
        let saved = sessions.open_evolution(
            &repository,
            name,
            rules.clone(),
            &mut store,
            options.clone(),
        )?;
        let evolution = match saved {
            Some(evolution) => evolution,
            None => {
                let first = Graph::open(&store, head.ok_or("there is no such course")?)?;
                Evolution::new(rules, &first, options)?
            }
        };
        nothing_ran_since(&Trace::default(), since)?;
        let session = evolution.session();
        if head != Some(session.revision()) {
            return Err("the branch does not end where the course does".into());
        }
        println!("opened {name} {}", session.ticks());
        println!("open_ms {:.1}", millis(start));
        Ok(Self {
            name: name.into(),
            repository,
            sessions,
            store,
            evolution,
            unsaved: vec![],
        })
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
        let sizes = evolved.commits.iter();
        let sizes = sizes.map(|c| c.segment().bytes().len() as u64);
        self.unsaved.extend(sizes);
        Ok(())
    }
    /// Save what is new, the evidence, the results, the graphs and the branch in
    /// one transaction.
    pub fn save(&mut self) -> Outcome<Save> {
        let ticks = self.ticks();
        println!("saving {ticks}");
        let (start, before) = (Instant::now(), encoded());
        let (repository, name) = (&mut self.repository, self.name.as_str());
        let (sessions, evolution) = (&self.sessions, &mut self.evolution);
        death::while_saving(|| {
            sessions.save_evolution_on(repository, name, Some(name), evolution)
        })?;
        let (written, encoded) = (self.sessions.written(), encoded() - before);
        let graphs = self.unsaved.len();
        println!(
            "saved {ticks} {} {} {} {graphs} {encoded}",
            written.entries, written.rows, written.results
        );
        Ok(Save {
            millis: millis(start),
            results: written.results,
            bytes: written.bytes,
            graph_bytes: self.unsaved.drain(..).sum(),
        })
    }
    /// Save another course that was not saved yet, with a branch of its own.
    pub fn save_other(&mut self, name: &str, evolution: &mut Evolution<Rules>) -> Outcome<()> {
        let (sessions, repository) = (&self.sessions, &mut self.repository);
        Ok(sessions.save_evolution_on(repository, name, Some(name), evolution)?)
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
