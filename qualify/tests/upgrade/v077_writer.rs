//! Writes files with Knotrail v0.7.7 for the test `upgrade` to take up.
//!
//! This is not built on this branch, because it uses the interface of
//! v0.7.7. Copy it into a checkout of that tag as `qualify/tests/write_old.rs`
//! together with `histories/{dice,model,plain,steps,ops}.rs`,
//! `evolutions/{lessons,script}.rs` and `upgrade/files.rs`, let `waits` in
//! `ops.rs` return the list itself as that release expects, and run
//! `KNOTRAIL_OLD_FILES=<directory> cargo test --release -p knotrail-qualify --test write_old`.
//!
//! For every seed it runs the first half of a history of a session and of
//! an evolution, saves each and publishes the commits.
#[path = "histories/dice.rs"]
mod dice;
#[allow(dead_code)]
#[path = "upgrade/files.rs"]
mod files;
#[allow(dead_code)]
#[path = "evolutions/lessons.rs"]
mod lessons;
#[allow(dead_code)]
#[path = "histories/model.rs"]
mod model;
#[path = "histories/ops.rs"]
mod ops;
#[allow(dead_code)]
#[path = "histories/plain.rs"]
mod plain;
#[allow(dead_code)]
#[path = "evolutions/script.rs"]
mod script;
#[allow(dead_code)]
#[path = "histories/steps.rs"]
mod steps;

use files::{evolution_dir, hex, room, session_dir, Meta};
use knotrail::{
    compute::{Archive, Call, Dependence, Evolution, Evolve, Limits, Operations, Session, Wait},
    ordered2::{commit, Edit, Graph, Occurrence, Outgoing, Repository, Verify},
    snapshot::{Id, Pin},
};
use ops::{Bytes, Ops};
use plain::Evidence;
use script::Act;
use std::{collections::BTreeMap, env, error::Error, fs, path::Path};
use steps::Change;

const LIMITS: Limits = Limits {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
};
type Outcome<T> = Result<T, Box<dyn Error>>;

fn session(dir: &Path, seed: u64) -> Outcome<()> {
    fs::create_dir_all(dir)?;
    let (mut model, steps) = steps::history(seed, files::STEPS);
    let mut repo = Repository::open(&dir.join(files::GRAPH))?;
    let mut store = repo.load(Verify::Now)?;
    let first = commit(&store, &[], &model.edits(None, false)?)?;
    repo.publish(files::MAIN, &first)?;
    let mut tip = first.admit(&mut store)?;
    let ops = Ops { all_history: false };
    let mut session = Session::new(ops, &Graph::open(&store, tip)?, LIMITS)?;
    let mut evidence = Evidence::default();
    let mut meta = Meta::default();
    for (at, step) in steps.iter().enumerate().take(steps.len() / 2) {
        if !evidence.allows(&model, &step.change) {
            continue;
        }
        let graph = Graph::open(&store, tip)?;
        let is_done = match &step.change {
            Change::Observe(values) => {
                let values = values.iter().map(|(node, value)| (*node, *value));
                session.observe(&graph, values).is_ok()
            }
            Change::Intervene { tick, node, value } => {
                session.intervene(&graph, *tick, *node, *value).is_ok()
            }
            Change::Withdraw { tick, node } => session.withdraw(&graph, *tick, *node).is_ok(),
            Change::Reinstate { tick, node } => session.reinstate(&graph, *tick, *node).is_ok(),
            Change::Revise(next) => {
                let prepared = commit(&store, &[tip], &next.edits(Some(&model), step.fine)?)?;
                let pin = prepared.clone().admit(&mut store)?;
                let is_followed = session.revise(&Graph::open(&store, pin)?).is_ok();
                if is_followed {
                    repo.publish(files::MAIN, &prepared)?;
                    tip = pin;
                }
                is_followed
            }
            Change::Cycle(_) => false,
        };
        if is_done {
            evidence.apply(&mut model, &step.change);
            meta.accepted.push(at);
        }
    }
    let archive = Archive::open(&dir.join(files::RESULTS), Bytes, room(seed))?;
    archive.save(files::SAVED, &session)?;
    meta.ticks = session.ticks();
    meta.pins = vec![hex(&tip)];
    Ok(meta.write(dir)?)
}
/// The operations of the histories with what their editors teach, in the
/// interface of v0.7.7.
struct Learner {
    ops: Ops,
    edits: BTreeMap<Id, Vec<Vec<Edit>>>,
}
impl Operations for Learner {
    type Value = u64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        self.ops.version()
    }
    fn identity(&self, value: &u64) -> Pin {
        self.ops.identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.ops.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.ops.dependence(edge, target)
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.ops.accepts_pending(edge)
    }
    fn waits(&self, call: &Call<'_, u64>) -> Vec<Wait> {
        self.ops.waits(call)
    }
    fn cost(&self, call: &Call<'_, u64>) -> u64 {
        self.ops.cost(call)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, &'static str> {
        self.ops.run(call)
    }
}
impl Evolve for Learner {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.edits.contains_key(&node.id)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let by_value = self.edits.get(&node.id).map_or(&[][..], |all| all);
        match by_value.len() as u64 {
            0 => vec![],
            count => by_value[(*value % count) as usize].clone(),
        }
    }
}
fn evolution(dir: &Path, seed: u64) -> Outcome<()> {
    fs::create_dir_all(dir)?;
    let script = script::script(seed, files::STEPS);
    let mut repo = Repository::open(&dir.join(files::GRAPH))?;
    let mut store = repo.load(Verify::Now)?;
    let mut pins: Vec<Pin> = vec![];
    for (at, base) in script.bases.iter().enumerate() {
        let prepared = commit(&store, &[], &base.edits(None, false)?)?;
        if !pins.contains(&prepared.pin()) {
            repo.publish(&format!("{}-{at}", files::BASE), &prepared)?;
        }
        pins.push(prepared.admit(&mut store)?);
    }
    let learner = Learner {
        ops: Ops { all_history: false },
        edits: lessons::edits(&script.lessons)?,
    };
    let mut evolution = Evolution::new(learner, &Graph::open(&store, pins[0])?, LIMITS)?;
    let mut meta = Meta::default();
    for (at, step) in script.steps.iter().enumerate().take(script.steps.len() / 2) {
        let done = match &step.act {
            Act::Observe(values) => {
                let values = values.iter().map(|(node, value)| (*node, *value));
                evolution.observe(&mut store, values)
            }
            Act::Intervene { tick, node, value } => {
                evolution.intervene(&mut store, *tick, *node, *value)
            }
            Act::Withdraw { tick, node } => evolution.withdraw(&mut store, *tick, *node),
            Act::Reinstate { tick, node } => evolution.reinstate(&mut store, *tick, *node),
            Act::Rebase(to) => evolution.rebase(&mut store, pins[*to]),
        };
        let Ok(evolved) = done else {
            continue;
        };
        meta.accepted.push(at);
        // A learned commit continues whatever its parent is, so each gets a
        // branch of its own where the repository takes one.
        for learned in &evolved.commits {
            let branch = format!("{}-{at}-{}", files::LEARNED, hex(&learned.pin()));
            meta.published += usize::from(repo.publish(&branch, learned).is_ok());
        }
    }
    let archive = Archive::open(&dir.join(files::RESULTS), Bytes, room(seed))?;
    archive.save_evolution(files::SAVED, &evolution)?;
    meta.ticks = evolution.session().ticks();
    meta.pins = vec![hex(&evolution.session().revision())];
    meta.pins.extend(pins.iter().map(hex));
    Ok(meta.write(dir)?)
}
#[test]
fn write_old_files() {
    let root = env::var(files::ROOT).expect("say where to write the files");
    let seeds = env::var(files::SEEDS).ok().and_then(|text| text.parse().ok());
    for seed in 1..=seeds.unwrap_or(files::DEFAULT_SEEDS) {
        let dir = session_dir(Path::new(&root), seed);
        session(&dir, seed).unwrap_or_else(|e| panic!("session of seed {seed}: {e}"));
        let dir = evolution_dir(Path::new(&root), seed);
        evolution(&dir, seed).unwrap_or_else(|e| panic!("evolution of seed {seed}: {e}"));
    }
}
