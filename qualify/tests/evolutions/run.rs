//! One history of a graph that learns, run by every contender and compared
//! after every step.
use crate::{
    crew::{during, stocked, Member, Outcome, Refused, Trials},
    learn::{admitted, learn, Learned},
    learner::Learner,
    model::Model,
    plain::{Evidence, Place, Stand},
    script::{all_ids, Act, Script, Step},
    sight::{against_cold, against_plain, capture, short, Differ, Extent, Sight, PLAIN},
};
use knotrail::{
    compute::{Evaluation, Evolution},
    ordered2::Store,
    snapshot::{Id, Pin},
};
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    env, fs,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const COLD: &str = "cold";
const LIVE: &str = "live";
const ATTACKED: &str = "after probes and refused calls";
const NO_ROOM: &str = "resumed, archive without room";
const TINY: &str = "resumed, archive with room for a few results";
const LARGE: &str = "resumed, archive with room for all";
const ON_DEMAND: &str = "resumed on demand";
const TINY_ROOM: u64 = 48;
const LARGE_ROOM: u64 = 1 << 20;
const SCRATCH: &str = "knotrail-evolutions";
const BEGIN: &str = "begin a cold evolution";
const REPLAY: &str = "make the changes of the history again in a cold evolution";
const DEMAND: &str = "establish one result on demand";
const SETTLE: &str = "settle at the end";
const CHECK: &str = "check itself";
const UNKNOWN_PANIC: &str = "a panic without a message";

/// What the histories of some seeds contained.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub steps: u64,
    pub accepted: u64,
    /// Changes that every contender refused, as the plain evaluator expected.
    pub refused: u64,
    pub ticks: u64,
    /// Results compared, over all contenders.
    pub places: u64,
    pub pending: u64,
    /// Ticks that ran on another commit than the tick before.
    pub learned: u64,
    pub occurrences_removed: u64,
    pub occurrences_back: u64,
    pub uses_removed: u64,
    pub uses_back: u64,
    /// A graph that a later tick has again, with another one between.
    pub graphs_again: u64,
    /// The same for the commit itself.
    pub commits_again: u64,
    pub rebased: u64,
    pub restarts: u64,
    pub asked: u64,
    /// Places that the contender on demand did not show when compared.
    pub hidden: u64,
    pub trials: Trials,
    /// How often the cold run refused a change, by the kind of refusal.
    pub refusals: BTreeMap<String, u64>,
}
impl Stats {
    pub fn add(&mut self, other: &Self) {
        let Self {
            steps,
            accepted,
            refused,
            ticks,
            places,
            pending,
            learned,
            occurrences_removed,
            occurrences_back,
            uses_removed,
            uses_back,
            graphs_again,
            commits_again,
            rebased,
            restarts,
            asked,
            hidden,
            trials,
            refusals,
        } = other;
        self.steps += steps;
        self.accepted += accepted;
        self.refused += refused;
        self.ticks += ticks;
        self.places += places;
        self.pending += pending;
        self.learned += learned;
        self.occurrences_removed += occurrences_removed;
        self.occurrences_back += occurrences_back;
        self.uses_removed += uses_removed;
        self.uses_back += uses_back;
        self.graphs_again += graphs_again;
        self.commits_again += commits_again;
        self.rebased += rebased;
        self.restarts += restarts;
        self.asked += asked;
        self.hidden += hidden;
        self.trials.probes += trials.probes;
        self.trials.refused += trials.refused;
        self.trials.stopped += trials.stopped;
        for (kind, count) in refusals {
            *self.refusals.entry(kind.clone()).or_default() += count;
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub step: usize,
    pub message: String,
}
static RUNS: AtomicU64 = AtomicU64::new(0);

struct Run<'a> {
    script: &'a Script,
    ids: BTreeSet<Id>,
    pins: Vec<Pin>,
    evidence: Evidence,
    base: usize,
    learned: Learned,
    /// The changes that were accepted, for the cold run to make again.
    log: Vec<Act>,
    cold: Sight,
    members: Vec<Member>,
    stats: Stats,
    dir: PathBuf,
}
impl Drop for Run<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
type Cold = (Evolution<Learner>, Store<'static>, BTreeSet<Pin>);

impl<'a> Run<'a> {
    fn new(seed: u64, script: &'a Script) -> Outcome<Self> {
        let run = RUNS.fetch_add(1, Relaxed);
        let dir = env::temp_dir().join(format!("{SCRATCH}-{}-{seed}-{run}", process::id()));
        fs::create_dir_all(&dir).map_err(during(BEGIN))?;
        let member =
            |name, evaluation| Member::new(name, &script.bases, &script.lessons, evaluation);
        let mut members = vec![member(LIVE, Evaluation::Eager)?];
        let mut attacked = member(ATTACKED, Evaluation::Eager)?;
        attacked.is_attacked = true;
        members.push(attacked);
        let rooms = [(NO_ROOM, 0), (TINY, TINY_ROOM), (LARGE, LARGE_ROOM)];
        for (at, (name, room)) in rooms.into_iter().enumerate() {
            let mut saving = member(name, Evaluation::Eager)?;
            saving.saves = Some((dir.join(format!("{at}.sqlite")), room));
            members.push(saving);
        }
        let mut lazy = member(ON_DEMAND, Evaluation::OnDemand)?;
        lazy.saves = Some((dir.join("lazy.sqlite"), TINY_ROOM));
        members.push(lazy);
        let (_, pins) = stocked(&script.bases)?;
        let ids = all_ids(script);
        let cold = members[0].sight(&ids)?;
        Ok(Self {
            script,
            ids,
            pins,
            evidence: Evidence::default(),
            base: 0,
            learned: Learned {
                models: vec![script.bases[0].clone()],
                ..Learned::default()
            },
            log: vec![],
            cold,
            members,
            stats: Stats::default(),
            dir,
        })
    }
    /// A new evolution that is given the accepted changes again and then
    /// one more.
    fn replay(&self, last: &Act) -> Outcome<Result<Cold, Refused>> {
        let script = self.script;
        let mut cold = Member::new(COLD, &script.bases, &script.lessons, Evaluation::Eager)?;
        let mut prepared: BTreeSet<Pin> = self.pins.iter().copied().collect();
        for act in &self.log {
            let done = cold.change(&self.pins, act)?;
            prepared.extend(done.map_err(during(REPLAY))?);
        }
        Ok(match cold.change(&self.pins, last)? {
            Ok(commits) => {
                prepared.extend(commits);
                Ok((cold.evolution, cold.store, prepared))
            }
            Err(refusal) => Err(refusal),
        })
    }
    fn step(&mut self, step: &Step) -> Outcome<()> {
        self.stats.steps += 1;
        let next = admitted(&self.evidence, self.base, &self.learned, &step.act);
        let ids = self.ids.clone();
        let (evolution, store, prepared) = match self.replay(&step.act)? {
            Ok(cold) => cold,
            Err(refusal) => return self.refused(step, next.ok(), &refusal),
        };
        let cold = capture(&evolution, &store, &ids)?;
        let unprepared = cold
            .ran_on
            .iter()
            .flatten()
            .find(|pin| !prepared.contains(*pin));
        if let Some(pin) = unprepared {
            let pin = short(&Some(*pin));
            return Err(format!(
                "a tick of the cold run is on commit {pin}, which no call returned"
            ));
        }
        let plainly =
            |why| format!("a cold evolution accepts what the plain evaluator refuses: {why}");
        let (evidence, base) = next.map_err(plainly)?;
        let histories = |place: Place| cold.held.get(&place)?.provenance;
        let first = &self.script.bases[base];
        let learned = learn(first, &evidence, &self.script.lessons, &histories).map_err(plainly)?;
        (self.evidence, self.base, self.learned, self.cold) = (evidence, base, learned, cold);
        self.log.push(step.act.clone());
        self.stats.accepted += 1;
        self.stats.rebased += u64::from(matches!(step.act, Act::Rebase(_)));
        let mut differ = against_plain(&self.learned, &self.evidence, &self.cold, &ids);
        for member in &mut self.members {
            let done = member.attempt(&self.pins, &ids, step, &mut self.stats.trials)?;
            if let Err(refusal) = done {
                let name = member.name;
                return Err(format!(
                    "{name:?} refuses what a cold evolution accepts: {refusal:?}"
                ));
            }
        }
        differ.extend(self.differences()?);
        self.judge(differ)?;
        if step.restart {
            self.stats.restarts += 1;
            for member in &mut self.members {
                member.restart(&self.script.bases, &self.script.lessons)?;
            }
            let differ = self.differences()?;
            self.judge(differ)?;
        }
        self.ask(step)
    }
    /// A change that the cold run refuses: the plain evaluator must not be
    /// able to follow it, and every contender must refuse it and stay as it is.
    fn refused(
        &mut self,
        step: &Step,
        next: Option<(Evidence, usize)>,
        refusal: &Refused,
    ) -> Outcome<()> {
        self.stats.refused += 1;
        let kind = format!("{refusal:?}");
        let kind = kind.split(['(', ' ', '{']).next().unwrap_or_default();
        let change = step.act.to_string();
        let change = change.split(' ').next().unwrap_or_default();
        *self
            .stats
            .refusals
            .entry(format!("{kind} of {change}"))
            .or_default() += 1;
        let histories = |place: Place| self.cold.held.get(&place)?.provenance;
        let follows = next.is_some_and(|(evidence, base)| {
            let first = &self.script.bases[base];
            learn(first, &evidence, &self.script.lessons, &histories).is_ok()
        });
        // With audits the plain evaluator would have to be told by a run
        // that does not exist.
        if follows && !self.script.has_audit {
            return Err(format!(
                "the plain evaluator can follow what a cold evolution refuses: {refusal:?}"
            ));
        }
        let ids = self.ids.clone();
        for member in &mut self.members {
            let before = member.sight(&ids)?;
            let done = member.attempt(&self.pins, &ids, step, &mut self.stats.trials)?;
            let name = member.name;
            if done.is_ok() {
                return Err(format!(
                    "{name:?} accepts what a cold evolution refuses: {refusal:?}"
                ));
            }
            if member.sight(&ids)? != before {
                return Err(format!(
                    "{name:?} is not as it was after it refused: {refusal:?}"
                ));
            }
        }
        Ok(())
    }
    fn differences(&mut self) -> Outcome<Vec<Differ>> {
        let mut differ = vec![];
        for member in &self.members {
            let sight = member.sight(&self.ids)?;
            let extent = match member.evaluation {
                Evaluation::Eager => Extent::Everything,
                Evaluation::OnDemand => Extent::Shown,
            };
            let hidden = sight.held.values().filter(|held| held.stand.is_none());
            if extent == Extent::Shown {
                self.stats.hidden += hidden.count() as u64;
            }
            differ.extend(against_cold(&self.cold, member.name, &sight, extent));
            self.stats.places += sight.held.len() as u64;
        }
        Ok(differ)
    }
    /// Ask the contender on demand for some places. They must then be shown.
    fn ask(&mut self, step: &Step) -> Outcome<()> {
        let ticks = self.evidence.ticks();
        let ids: Vec<Id> = self.ids.iter().copied().collect();
        for (tick, node) in &step.asks {
            let (tick, node) = (tick % ticks.max(1), ids[(node % ids.len() as u64) as usize]);
            let is_there = self.learned.stands.contains_key(&(tick, node));
            if !is_there || !self.learned.models[tick as usize].nodes.contains_key(&node) {
                continue;
            }
            self.stats.asked += 1;
            for member in &mut self.members {
                if member.evaluation != Evaluation::OnDemand {
                    continue;
                }
                let asked = member.evolution.demand(&member.store, tick, [node]);
                asked.map_err(during(DEMAND))?;
                if member.evolution.session().status(tick, node).is_none() {
                    let name = member.name;
                    return Err(format!(
                        "{name:?} shows nothing at tick {tick}, occurrence {node} after it was asked for"
                    ));
                }
            }
        }
        let differ = self.differences()?;
        self.judge(differ)
    }
    /// Fail with the first difference and with what each side sees there.
    fn judge(&self, mut differ: Vec<Differ>) -> Outcome<()> {
        differ.sort();
        let Some(first) = differ.first() else {
            return Ok(());
        };
        let here = differ
            .iter()
            .filter(|d| (d.tick, d.node) == (first.tick, first.node));
        let all: Vec<String> = here.map(|d| format!("\n  {}", d.what)).collect();
        let mut message = match (first.tick, first.node) {
            (Some(tick), Some(node)) => {
                format!("first difference at tick {tick}, occurrence {node}")
            }
            (Some(tick), None) => format!("first difference at tick {tick}"),
            (None, Some(node)) => format!("first difference at occurrence {node}"),
            (None, None) => "the contenders differ as a whole".to_string(),
        };
        if let Some(tick) = first.tick {
            let pin = self.cold.ran_on.get(tick as usize).copied().flatten();
            message += &format!(", which the cold run has on commit {}", short(&pin));
        }
        message += &all.concat();
        if let (Some(tick), Some(node)) = (first.tick, first.node) {
            message += &self.inputs(tick, node)?;
        }
        Err(message)
    }
    /// The inputs of one occurrence as each contender has them.
    fn inputs(&self, tick: u64, node: Id) -> Outcome<String> {
        let mut text = String::new();
        let model = self.learned.models.get(tick as usize);
        let plain = |place: Place| format!("{:?}", self.learned.stands.get(&place));
        text += &seen(PLAIN, model, tick, node, &plain);
        let cold = |place: Place| format!("{:?}", self.cold.held.get(&place));
        let graph = self.cold.graphs.get(tick as usize).and_then(|g| g.as_ref());
        text += &seen(COLD, graph, tick, node, &cold);
        for member in &self.members {
            let sight = member.sight(&self.ids)?;
            let held = |place: Place| format!("{:?}", sight.held.get(&place));
            let graph = sight.graphs.get(tick as usize).and_then(|g| g.as_ref());
            text += &seen(member.name, graph, tick, node, &held);
        }
        Ok(text)
    }
    /// What remains to be compared when a history is over.
    fn finish(&mut self) -> Outcome<()> {
        let ticks = self.evidence.ticks();
        for member in &mut self.members {
            let settled = member.evolution.settle(&member.store);
            settled.map_err(during(SETTLE))?;
            member.evaluation = Evaluation::Eager;
            let name = member.name;
            let checked = member.evolution.check(&member.store, 0..ticks);
            let wrong = checked.map_err(during(CHECK))?;
            if !wrong.is_empty() {
                return Err(format!(
                    "{name:?} finds results of its own wrong: {wrong:?}"
                ));
            }
        }
        let differ = self.differences()?;
        self.judge(differ)?;
        self.cover();
        Ok(())
    }
    /// Count what the history came to contain.
    fn cover(&mut self) {
        let models = &self.learned.models;
        let stats = &mut self.stats;
        stats.ticks += self.evidence.ticks();
        let waiting = |stand: &&Stand| matches!(stand, Stand::Pending(_));
        stats.pending += self.learned.stands.values().filter(waiting).count() as u64;
        let nodes = |model: &Model| model.nodes.keys().copied().collect::<BTreeSet<Id>>();
        let uses = |model: &Model| {
            let uses = model.nodes.values().flat_map(|node| &node.uses);
            uses.map(|edge| edge.id).collect::<BTreeSet<Id>>()
        };
        let mut gone: (BTreeSet<Id>, BTreeSet<Id>) = Default::default();
        for (at, pair) in models.windows(2).enumerate() {
            let (before, after) = (&pair[0], &pair[1]);
            stats.learned += u64::from(self.cold.ran_on.get(at) != self.cold.ran_on.get(at + 1));
            let removed: BTreeSet<Id> = nodes(before).difference(&nodes(after)).copied().collect();
            let unused: BTreeSet<Id> = uses(before).difference(&uses(after)).copied().collect();
            stats.occurrences_removed += removed.len() as u64;
            stats.uses_removed += unused.len() as u64;
            let (added, used) = (nodes(after), uses(after));
            let back = added
                .iter()
                .filter(|id| removed_before(&gone.0, before, id));
            stats.occurrences_back += back.count() as u64;
            let old = uses(before);
            let back = used
                .iter()
                .filter(|id| gone.1.contains(id) && !old.contains(id));
            stats.uses_back += back.count() as u64;
            gone.0.extend(removed);
            gone.1.extend(unused);
            let earlier = at.saturating_sub(1);
            let again = (0..earlier).any(|old| models[old] == *after && models[at] != *after);
            stats.graphs_again += u64::from(again);
            let pins = &self.cold.ran_on;
            let again =
                (0..earlier).any(|old| pins[old] == pins[at + 1] && pins[at] != pins[at + 1]);
            stats.commits_again += u64::from(again);
        }
    }
}
fn removed_before(gone: &BTreeSet<Id>, before: &Model, id: &Id) -> bool {
    gone.contains(id) && !before.nodes.contains_key(id)
}
/// The row of an occurrence in one contender's graph of a tick, with what
/// that contender holds at the place each use reads.
fn seen(
    name: &str,
    model: Option<&Model>,
    tick: u64,
    node: Id,
    held: &dyn Fn(Place) -> String,
) -> String {
    let mut text = format!("\n  as {name:?} has it:");
    let Some(declared) = model.and_then(|model| model.nodes.get(&node)) else {
        return text + " its graph of that tick has no such occurrence";
    };
    text += &format!(" {:?} needing {}", declared.kind, declared.needed);
    for edge in &declared.uses {
        let read = match tick.checked_sub(edge.delay) {
            Some(earlier) => held((earlier, edge.target)),
            None => "before the first tick".to_string(),
        };
        text += &format!("\n    {edge}: {read}");
    }
    text
}
fn said(panic: Box<dyn Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
    format!("panicked: {}", text.unwrap_or(UNKNOWN_PANIC.into()))
}
/// Run one history. A failure names the step it happened at.
pub fn run(seed: u64, script: &Script, steps: &[Step]) -> Result<Stats, Failure> {
    let mut at = 0;
    let all = AssertUnwindSafe(|| -> Outcome<Stats> {
        let mut run = Run::new(seed, script)?;
        for step in steps {
            run.step(step)?;
            at += 1;
        }
        run.finish()?;
        Ok(run.stats.clone())
    });
    let done = catch_unwind(all).unwrap_or_else(|panic| Err(said(panic)));
    done.map_err(|message| Failure { step: at, message })
}
