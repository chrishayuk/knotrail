//! Files that an older release wrote are taken up and continued.
//!
//! `upgrade/v077_writer.rs` runs the first half of a history of a session
//! and of an evolution with Knotrail v0.7.7, saves each and publishes the
//! commits. Here the same histories run from nothing, the saved ones are
//! resumed from those files in a store loaded from that repository, and both
//! go on to the end. After every step the resumed one must equal the run
//! from nothing and the plain evaluator. Once on the way it is saved by this
//! release into the file that the older one wrote, and resumed from it.
//!
//! The tests are ignored unless asked for, because the files have to be
//! written first. `KNOTRAIL_OLD_FILES` says where they are.
#[allow(dead_code)]
#[path = "evolutions/crew.rs"]
mod crew;
#[path = "histories/dice.rs"]
mod dice;
#[allow(dead_code)]
#[path = "upgrade/files.rs"]
mod files;
#[path = "evolutions/learn.rs"]
mod learn;
#[path = "evolutions/learner.rs"]
mod learner;
#[path = "evolutions/lessons.rs"]
mod lessons;
#[path = "histories/model.rs"]
mod model;
#[path = "histories/ops.rs"]
mod ops;
#[path = "histories/plain.rs"]
mod plain;
#[allow(dead_code)]
#[path = "evolutions/script.rs"]
mod script;
#[allow(dead_code)]
#[path = "evolutions/sight.rs"]
mod sight;
#[allow(dead_code)]
#[path = "histories/steps.rs"]
mod steps;
#[allow(dead_code)]
#[path = "histories/view.rs"]
mod view;

use crew::{options, stocked, Member};
use files::{evolution_dir, hex, room, session_dir, Meta};
use knotrail::{
    compute::{Archive, Evaluation, Options, Session},
    ordered2::{commit, Durability, Graph, Repository, Store, Verify},
    Id, Pin,
};
use learn::{admitted, learn, Learned};
use learner::Learner;
use model::Model;
use ops::{Bytes, Ops};
use plain::{Evidence, Place, Plain};
use script::all_ids;
use sight::Extent;
use std::{
    collections::BTreeSet,
    env,
    fmt::Debug,
    fs,
    path::{Path, PathBuf},
    process,
    sync::Arc,
};
use steps::Change;
use view::{capture, Provenance};

const UNSET: &str = "KNOTRAIL_OLD_FILES must name the directory that the older release wrote to";
const SCRATCH: &str = "knotrail-upgrade";
const COLD: &str = "cold";
const TAKEN_UP: &str = "taken up from the file of the older release";
const SAVED_AGAIN: &str = "saved by this release into the older file and resumed";
const UNSAVED: &str = "the archive of the older release has nothing under its name";
const OPERATIONS: usize = 1 << 20;

type Outcome<T> = Result<T, String>;

fn text(error: impl Debug) -> String {
    format!("{error:?}")
}
fn limits() -> Options {
    Options {
        operations: OPERATIONS,
        ..Options::DEFAULT
    }
}
/// What was taken up and compared.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    seeds: u64,
    /// Steps that the older release made and this one made again from nothing.
    made_before: u64,
    /// Steps made after the file was taken up.
    continued: u64,
    /// Results compared with the run from nothing.
    places: u64,
    ticks: u64,
    /// Learned commits that the older repository took.
    published: u64,
}
/// A copy of what the older release wrote, since taking it up changes it.
struct Copied(PathBuf);
impl Copied {
    fn of(from: &Path, seed: u64) -> Outcome<Self> {
        let name = from
            .file_name()
            .map(|name| name.to_string_lossy().to_string());
        let to = format!(
            "{SCRATCH}-{}-{seed}-{}",
            process::id(),
            name.unwrap_or_default()
        );
        let to = env::temp_dir().join(to);
        fs::create_dir_all(&to).map_err(text)?;
        for entry in fs::read_dir(from).map_err(text)? {
            let entry = entry.map_err(text)?;
            fs::copy(entry.path(), to.join(entry.file_name())).map_err(text)?;
        }
        Ok(Self(to))
    }
}
impl Drop for Copied {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// The commit of some edits on a parent, which the store may hold already.
fn committed(
    store: &mut Store<'static>,
    parents: &[Pin],
    to: &Model,
    from: Option<&Model>,
    fine: bool,
) -> Outcome<(Pin, bool)> {
    let prepared = commit(store, parents, &to.edits(from, fine).map_err(text)?).map_err(text)?;
    let pin = prepared.pin();
    let was_there = Graph::open(store, pin).is_ok();
    if !was_there {
        prepared.admit(store).map_err(text)?;
    }
    Ok((pin, was_there))
}
/// A session with the graph and the evidence it follows.
struct Followed {
    session: Session<Ops>,
    tip: Pin,
}
impl Followed {
    /// Make a change as the older release made it. Says whether it was
    /// accepted.
    fn change(
        &mut self,
        store: &Store<'static>,
        change: &Change,
        next: Option<Pin>,
    ) -> Outcome<bool> {
        let graph = Graph::open(store, self.tip).map_err(text)?;
        Ok(match change {
            Change::Observe(values) => {
                let values = values.iter().map(|(node, value)| (*node, *value));
                self.session.observe(&graph, values).is_ok()
            }
            Change::Intervene { tick, node, value } => {
                self.session.intervene(&graph, *tick, *node, *value).is_ok()
            }
            Change::Withdraw { tick, node } => self.session.withdraw(&graph, *tick, *node).is_ok(),
            Change::Reinstate { tick, node } => {
                self.session.reinstate(&graph, *tick, *node).is_ok()
            }
            Change::Revise(_) => {
                let pin = next.ok_or("a revision without its commit")?;
                let graph = Graph::open(store, pin).map_err(text)?;
                let is_followed = self.session.revise(&graph).is_ok();
                if is_followed {
                    self.tip = pin;
                }
                is_followed
            }
            Change::Cycle(_) => false,
        })
    }
}
fn resumed(file: &Path, seed: u64, store: &Store<'static>, tip: Pin) -> Outcome<Followed> {
    let archive = Archive::open(file, Bytes, room(seed)).map_err(text)?;
    let ops = Ops { all_history: false };
    let found = Arc::new(archive).resume(files::SAVED, ops, store, limits());
    let mut session = found.map_err(text)?.ok_or(UNSAVED)?;
    if session.revision() != tip {
        return Err(format!(
            "the saved session follows commit {}, the run from nothing {}",
            hex(&session.revision()),
            hex(&tip)
        ));
    }
    let graph = Graph::open(store, tip).map_err(text)?;
    session.settle(&graph).map_err(text)?;
    Ok(Followed { session, tip })
}
fn session(root: &Path, seed: u64, tally: &mut Tally) -> Outcome<()> {
    let copied = Copied::of(&session_dir(root, seed), seed)?;
    let dir = &copied.0;
    let meta = Meta::read(dir).map_err(text)?;
    let (mut model, steps) = steps::history(seed, files::STEPS);
    let half = steps.len() / 2;
    let repo = Repository::open(&dir.join(files::GRAPH), Durability::System).map_err(text)?;
    let mut store = repo.load(Verify::Now).map_err(text)?;
    let (first, was_there) = committed(&mut store, &[], &model, None, false)?;
    if !was_there {
        return Err("the older repository lacks the first commit as this release makes it".into());
    }
    let ops = Ops { all_history: false };
    let graph = Graph::open(&store, first).map_err(text)?;
    let session = Session::new(ops, &graph, limits()).map_err(text)?;
    let mut cold = Followed {
        session,
        tip: first,
    };
    let mut taken: Option<Followed> = None;
    let mut evidence = Evidence::default();
    let mut accepted = vec![];
    let mut unpublished = vec![];
    let again = half + (seed as usize % (steps.len() - half));
    for (at, step) in steps.iter().enumerate() {
        let where_ = |what: String| format!("step {at} ({}): {what}", step.change);
        if at == half {
            if accepted != meta.accepted {
                return Err(format!(
                    "v0.7.7 accepted steps {:?} of the first half, this release {accepted:?}",
                    meta.accepted
                ));
            }
            if meta.pins.first() != Some(&hex(&cold.tip)) {
                return Err("v0.7.7 followed another commit than this release".into());
            }
            let found = resumed(&dir.join(files::RESULTS), seed, &store, cold.tip)?;
            compare(&cold, &found, &model, &evidence, TAKEN_UP, tally)?;
            taken = Some(found);
        }
        if !evidence.allows(&model, &step.change) {
            continue;
        }
        let next = match &step.change {
            Change::Revise(next) => {
                let made = committed(&mut store, &[cold.tip], next, Some(&model), step.fine)?;
                if at < half && !made.1 {
                    // Refused commits are made as well, and only those are new here.
                    unpublished.push(made.0);
                }
                Some(made.0)
            }
            _ => None,
        };
        let is_done = cold.change(&store, &step.change, next)?;
        if is_done && next.is_some_and(|pin| unpublished.contains(&pin)) {
            return Err(where_(
                "the older repository lacks a commit that was followed".into(),
            ));
        }
        if let Some(taken) = &mut taken {
            if taken.change(&store, &step.change, next)? != is_done {
                return Err(where_("accepted by one and refused by the other".into()));
            }
            tally.continued += 1;
        } else {
            tally.made_before += 1;
        }
        if is_done {
            evidence.apply(&mut model, &step.change);
            accepted.push(at);
        }
        if let Some(found) = &taken {
            compare(&cold, found, &model, &evidence, TAKEN_UP, tally).map_err(where_)?;
        }
        if let (Some(found), true) = (&taken, at == again) {
            let file = dir.join(files::RESULTS);
            let archive = Archive::open(&file, Bytes, room(seed)).map_err(text)?;
            archive.save(files::SAVED, &found.session).map_err(text)?;
            drop(archive);
            let found = resumed(&file, seed, &store, cold.tip)?;
            compare(&cold, &found, &model, &evidence, SAVED_AGAIN, tally).map_err(where_)?;
            taken = Some(found);
        }
    }
    tally.ticks += cold.session.ticks();
    Ok(())
}
/// The taken-up session against the run from nothing, and that against the
/// plain evaluator.
fn compare(
    cold: &Followed,
    found: &Followed,
    model: &Model,
    evidence: &Evidence,
    name: &str,
    tally: &mut Tally,
) -> Outcome<()> {
    let (cold, found) = (
        capture(&cold.session, model),
        capture(&found.session, model),
    );
    let histories = |place: Place| cold.held.get(&place)?.provenance;
    let plain = Plain::new(model, evidence, &histories).all();
    tally.places += plain.len() as u64;
    let differ = view::against_plain(&plain, evidence, COLD, &cold);
    let differ = differ.or(view::against_cold(&cold, name, &found, Provenance::Kept));
    match differ {
        Some(differ) => Err(format!(
            "tick {:?}, occurrence {:?}: {}",
            differ.tick, differ.node, differ.what
        )),
        None => Ok(()),
    }
}
/// The evolution taken up against the run from nothing and the plain
/// evaluator that learns.
fn agree(
    cold: &Member,
    found: &Member,
    learned: &Learned,
    evidence: &Evidence,
    ids: &BTreeSet<Id>,
    tally: &mut Tally,
) -> Outcome<()> {
    let (cold_sight, sight) = (cold.sight(ids)?, found.sight(ids)?);
    tally.places += sight.held.len() as u64;
    let mut differ = sight::against_plain(learned, evidence, &cold_sight, ids);
    differ.extend(sight::against_cold(
        &cold_sight,
        found.name,
        &sight,
        Extent::Everything,
    ));
    differ.sort();
    match differ.first() {
        Some(differ) => Err(format!(
            "tick {:?}, occurrence {:?}: {}",
            differ.tick, differ.node, differ.what
        )),
        None => Ok(()),
    }
}
fn evolution(root: &Path, seed: u64, tally: &mut Tally) -> Outcome<()> {
    let copied = Copied::of(&evolution_dir(root, seed), seed)?;
    let dir = &copied.0;
    let meta = Meta::read(dir).map_err(text)?;
    tally.published += meta.published as u64;
    let script = script::script(seed, files::STEPS);
    let ids = all_ids(&script);
    let half = script.steps.len() / 2;
    let (_, pins) = stocked(&script.bases)?;
    let mut cold = Member::new(COLD, &script.bases, &script.lessons, Evaluation::Eager)?;
    let mut taken: Option<Member> = None;
    let mut evidence = Evidence::default();
    let mut base = 0;
    let mut learned = Learned {
        models: vec![script.bases[0].clone()],
        ..Learned::default()
    };
    let mut accepted = vec![];
    let again = half + (seed as usize % (script.steps.len() - half));
    for (at, step) in script.steps.iter().enumerate() {
        let where_ = |what: String| format!("step {at} ({}): {what}", step.act);
        if at == half {
            if accepted != meta.accepted {
                return Err(format!(
                    "v0.7.7 accepted steps {:?} of the first half, this release {accepted:?}",
                    meta.accepted
                ));
            }
            let mut expected = vec![hex(&cold.evolution.session().revision())];
            expected.extend(pins.iter().map(hex));
            if meta.pins != expected {
                return Err("v0.7.7 made other commits than this release".into());
            }
            let repo = Repository::open(&dir.join(files::GRAPH), Durability::System);
            let mut store = repo.map_err(text)?.load(Verify::Now).map_err(text)?;
            let archive = Archive::open(&dir.join(files::RESULTS), Bytes, room(seed));
            let learner = Learner::new(&script.lessons).map_err(text)?;
            let found = Arc::new(archive.map_err(text)?).resume_evolution(
                files::SAVED,
                learner,
                &mut store,
                options(Evaluation::Eager),
            );
            let (mut evolution, _) = found.map_err(text)?.ok_or(UNSAVED)?;
            evolution.settle(&store).map_err(text)?;
            let found = Member {
                name: TAKEN_UP,
                evolution,
                store,
                is_attacked: false,
                saves: Some((dir.join(files::RESULTS), room(seed))),
                evaluation: Evaluation::Eager,
            };
            agree(&cold, &found, &learned, &evidence, &ids, tally)?;
            taken = Some(found);
        }
        let next = admitted(&evidence, base, &learned, &step.act);
        let is_done = cold.change(&pins, &step.act)?.is_ok();
        if let Some(taken) = &mut taken {
            if taken.change(&pins, &step.act)?.is_ok() != is_done {
                return Err(where_("accepted by one and refused by the other".into()));
            }
            tally.continued += 1;
        } else {
            tally.made_before += 1;
        }
        if is_done {
            let sight = cold.sight(&ids)?;
            let histories = |place: Place| sight.held.get(&place)?.provenance;
            let followed = next.and_then(|(evidence, base)| {
                let first = &script.bases[base];
                let learned = learn(first, &evidence, &script.lessons, &histories)?;
                Ok((evidence, base, learned))
            });
            (evidence, base, learned) = followed.map_err(|why| where_(why.to_string()))?;
            accepted.push(at);
        }
        if let Some(found) = &mut taken {
            agree(&cold, found, &learned, &evidence, &ids, tally).map_err(where_)?;
            if at == again {
                found.restart(&script.bases, &script.lessons)?;
                found.name = SAVED_AGAIN;
                agree(&cold, found, &learned, &evidence, &ids, tally).map_err(where_)?;
            }
        }
    }
    tally.ticks += evidence.ticks();
    Ok(())
}
fn all(what: &str, one: fn(&Path, u64, &mut Tally) -> Outcome<()>) {
    let root = PathBuf::from(env::var(files::ROOT).expect(UNSET));
    let seeds = env::var(files::SEEDS)
        .ok()
        .and_then(|text| text.parse().ok());
    let mut tally = Tally::default();
    for seed in 1..=seeds.unwrap_or(files::DEFAULT_SEEDS) {
        one(&root, seed, &mut tally).unwrap_or_else(|why| panic!("{what} of seed {seed}: {why}"));
        tally.seeds += 1;
    }
    println!("{what}s taken up from v0.7.7: {tally:#?}");
    assert!(
        tally.continued > 0 && tally.places > 0,
        "nothing was continued"
    );
}
#[test]
#[ignore = "needs files written by v0.7.7, and the converter, since this version refuses their repositories: see qualify/tests/upgrade/v077_writer.rs"]
fn sessions_of_v077_continue() {
    all("session", session);
}
#[test]
#[ignore = "needs files written by v0.7.7, and the converter, since this version refuses their repositories: see qualify/tests/upgrade/v077_writer.rs"]
fn evolutions_of_v077_continue() {
    all("evolution", evolution);
}
