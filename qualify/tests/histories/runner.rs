//! Runs one history through every contender and compares them after each step.
use crate::{
    contender::{act, during, text, Arena, Contender, Outcome, Trials, OPERATIONS},
    model::{Model, Use},
    ops::Ops,
    plain::{Evidence, Place, Plain, Stand},
    steps::{Attack, Change, Step, Unasked},
    unasked::{Counts, Lazy},
    view::{
        against_cold, against_plain, capture, found_against, seen_by, seen_plainly, short, unsound,
        Differ, Provenance, View,
    },
};
use knotrail::{
    compute::{Evaluation, Options, Refusal, Schedule, Session},
    snapshot::Pin,
};
use std::{
    any::Any,
    collections::BTreeMap,
    env, fs,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const COLD: &str = "cold";
const NET: &str = "cold with every use depending on history";
const STRICT: &str = "strict";
const SKIPPING: &str = "value-sensitive";
const RESUMED: &str = "resumed";
const ATTACKED: &str = "after rolled-back attempts";
const COMBINED: &str = "value-sensitive, attacked and resumed";
const BEGIN: &str = "begin a cold session";
const REPLAY: &str = "make the changes of the history again in a cold session";
const SUPPLY: &str = "give a cold session on the last commit the evidence as it stands";
const FIND: &str = "work out provenance";
const CHECK: &str = "check itself";
const ON_DEMAND: &str = "on demand";
const ON_DEMAND_SKIPPING: &str = "on demand, skipping provenance at times";
const LAST: &str = "after a last settle";
const SCRATCH: &str = "knotrail-histories";
const CYCLE_ACCEPTED: &str = "accepted a commit whose undelayed uses form a cycle";
const UNKNOWN_PANIC: &str = "a panic without a message";
const FEW: usize = 64;
const SOME_WORKERS: usize = 3;

/// What a run of histories covered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Steps made and compared.
    pub steps: u64,
    /// Steps left out because a shrunk history no longer allowed them.
    pub skipped: u64,
    /// Results compared: a tick and an occurrence in one contender.
    pub places: u64,
    /// Of those in the plain evaluator, how many were pending.
    pub pending: u64,
    /// Places of which a value-sensitive session kept no provenance.
    pub unkept: u64,
    /// Commits with a cycle that every session refused.
    pub cycles: u64,
    /// Revisions after which no result at any tick so far was different.
    pub silent: u64,
    /// Of those, how many gave another result at a later step.
    pub later: u64,
    /// Steps at which two occurrences had equal values at every tick.
    pub equals: u64,
    pub trials: Trials,
    pub shape: Shape,
    /// What the sessions on demand went through.
    pub unasked: Counts,
}
/// What the graphs of the histories contained, counted at every step, and
/// what their revisions did to rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Rows that gained a use, lost one, or kept their uses in another order.
    pub added: u64,
    pub removed: u64,
    pub reordered: u64,
    /// Occurrences that a revision added.
    pub occurrences: u64,
    /// Rows that use one target more than once.
    pub doubled: u64,
    /// Uses that read an earlier tick, their own occurrence's among them.
    pub delayed: u64,
    pub own: u64,
    /// Uses that depend on the value alone, and on history.
    pub by_value: u64,
    pub by_history: u64,
    /// Uses whose reader goes on while the target is pending.
    pub maybe: u64,
}
impl Shape {
    fn fields(&mut self) -> [&mut u64; 10] {
        [
            &mut self.added,
            &mut self.removed,
            &mut self.reordered,
            &mut self.occurrences,
            &mut self.doubled,
            &mut self.delayed,
            &mut self.own,
            &mut self.by_value,
            &mut self.by_history,
            &mut self.maybe,
        ]
    }
    /// Whether any of the counts is still zero.
    pub fn lacks_something(mut self) -> bool {
        self.fields().iter().any(|count| **count == 0)
    }
    fn add(&mut self, mut other: Self) {
        for (sum, more) in self.fields().into_iter().zip(other.fields()) {
            *sum += *more;
        }
    }
    fn count(&mut self, before: &Model, now: &Model) {
        for (id, node) in &now.nodes {
            let ids = |uses: &[Use]| uses.iter().map(|edge| edge.id).collect::<Vec<_>>();
            let new = ids(&node.uses);
            let old = before.nodes.get(id).map_or(vec![], |old| ids(&old.uses));
            let kept = |from: &[u64], other: &[u64]| {
                let both = from.iter().filter(|id| other.contains(id));
                both.copied().collect::<Vec<_>>()
            };
            self.added += u64::from(new.iter().any(|id| !old.contains(id)));
            self.removed += u64::from(old.iter().any(|id| !new.contains(id)));
            self.reordered += u64::from(kept(&new, &old) != kept(&old, &new));
            self.occurrences += u64::from(!before.nodes.contains_key(id));
            let mut targets: Vec<_> = node.uses.iter().map(|edge| edge.target).collect();
            targets.sort_unstable();
            targets.dedup();
            self.doubled += u64::from(targets.len() < node.uses.len());
            for edge in &node.uses {
                self.delayed += u64::from(edge.delay > 0);
                self.own += u64::from(edge.delay > 0 && edge.target == *id);
                self.by_value += u64::from(edge.alone);
                self.by_history += u64::from(!edge.alone);
                self.maybe += u64::from(edge.maybe);
            }
        }
    }
}
impl Stats {
    pub fn add(&mut self, other: &Self) {
        self.steps += other.steps;
        self.skipped += other.skipped;
        self.places += other.places;
        self.pending += other.pending;
        self.unkept += other.unkept;
        self.cycles += other.cycles;
        self.silent += other.silent;
        self.later += other.later;
        self.equals += other.equals;
        self.trials.probes += other.trials.probes;
        self.trials.refused += other.trials.refused;
        self.trials.stopped += other.trials.stopped;
        self.trials.lazy += other.trials.lazy;
        self.trials.released += other.trials.released;
        self.trials.restarts += other.trials.restarts;
        self.shape.add(other.shape);
        self.unasked.add(other.unasked);
    }
}
/// Why a history failed, and at which of its steps.
#[derive(Clone, Debug)]
pub struct Failure {
    pub step: usize,
    pub message: String,
}
/// A change of a probe that the history allows, with the commits before and
/// after it.
struct Trial<'a> {
    change: &'a Change,
    now: Pin,
    next: Pin,
}
struct Run {
    arena: Arena,
    tip: Pin,
    model: Model,
    evidence: Evidence,
    /// Every change that was made, with the commit it led to.
    applied: Vec<(Change, Pin)>,
    contenders: Vec<Contender>,
    /// Sessions that compute on demand and need not show every result.
    lazy: Vec<Lazy>,
    stats: Stats,
    /// What the plain evaluator gave after the step before.
    last: BTreeMap<Place, Stand>,
    /// The graph before a revision that changed no result so far.
    silent: Option<Model>,
    dir: PathBuf,
}
impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Run {
    fn new(seed: u64, first: &Model) -> Outcome<Self> {
        static RUNS: AtomicU64 = AtomicU64::new(0);
        let run = RUNS.fetch_add(1, Relaxed);
        let dir = env::temp_dir().join(format!("{SCRATCH}-{}-{seed}-{run}", process::id()));
        fs::create_dir_all(&dir).map_err(text)?;
        let (arena, tip) = Arena::new(first)?;
        let graph = arena.graph(tip)?;
        let limits = |workers, remembered| Options {
            operations: OPERATIONS,
            workers,
            remembered,
            ..Options::DEFAULT
        };
        let mut contenders = vec![];
        // Name, whether it skips provenance, is attacked and restarts, its
        // limits, and whether it finishes one operation before the next.
        let kinds = [
            (STRICT, false, false, false, limits(1, OPERATIONS), false),
            (SKIPPING, true, false, false, limits(1, OPERATIONS), false),
            (
                RESUMED,
                false,
                false,
                true,
                limits(SOME_WORKERS, FEW),
                false,
            ),
            (ATTACKED, false, true, false, limits(1, OPERATIONS), true),
            (COMBINED, true, true, true, limits(1, 0), false),
        ];
        for (at, kind) in kinds.into_iter().enumerate() {
            let (name, skips, is_attacked, restarts, limits, in_turn) = kind;
            let ops = Ops { all_history: false };
            let schedule = match in_turn {
                true => Schedule::OneByOne,
                false => Schedule::Waves,
            };
            let options = Options { schedule, ..limits };
            let mut contender = Contender {
                name,
                session: Session::new(ops, &graph, options.clone()).map_err(text)?,
                skips,
                is_attacked,
                restarts,
                options,
                file: dir.join(at.to_string()),
            };
            if skips {
                contender.skip(&graph)?;
            }
            contenders.push(contender);
        }
        let lazy = vec![
            Lazy::new(ON_DEMAND, &graph, false, dir.join(ON_DEMAND))?,
            Lazy::new(
                ON_DEMAND_SKIPPING,
                &graph,
                true,
                dir.join(ON_DEMAND_SKIPPING),
            )?,
        ];
        Ok(Self {
            arena,
            tip,
            model: first.clone(),
            evidence: Evidence::default(),
            applied: vec![],
            contenders,
            lazy,
            stats: Stats::default(),
            last: BTreeMap::new(),
            silent: None,
            dir,
        })
    }
    fn all(mut self, steps: &[Step]) -> Result<Stats, Failure> {
        for (at, step) in steps.iter().enumerate() {
            let failed = |message| Failure { step: at, message };
            self.step(step).map_err(failed)?;
        }
        let failed = |message| Failure {
            step: steps.len().saturating_sub(1),
            message,
        };
        self.audit().map_err(failed)?;
        for lazy in &self.lazy {
            self.stats.unasked.add(lazy.counts);
        }
        Ok(self.stats)
    }
    /// The changes of a probe that make sense one after the other, each with
    /// the commits it starts from and leads to.
    fn trials<'a>(&mut self, probes: &'a [Change]) -> Outcome<Vec<Trial<'a>>> {
        let (mut now, mut model) = (self.tip, self.model.clone());
        let mut evidence = self.evidence.clone();
        let mut trials = vec![];
        for change in probes {
            if !evidence.allows(&model, change) {
                continue;
            }
            let next = match change {
                Change::Revise(to) | Change::Cycle(to) => {
                    self.arena.commit(now, &model, to, false)?
                }
                _ => now,
            };
            trials.push(Trial { change, now, next });
            if !matches!(change, Change::Cycle(_)) {
                evidence.apply(&mut model, change);
                now = next;
            }
        }
        Ok(trials)
    }
    fn step(&mut self, step: &Step) -> Outcome<()> {
        if !self.evidence.allows(&self.model, &step.change) {
            self.stats.skipped += 1;
            return Ok(());
        }
        let is_cycle = matches!(step.change, Change::Cycle(_));
        let next = match &step.change {
            Change::Revise(to) | Change::Cycle(to) => {
                self.arena.commit(self.tip, &self.model, to, step.fine)?
            }
            _ => self.tip,
        };
        let trials = self.trials(&step.probes)?;
        for at in 0..self.contenders.len() {
            let name = self.contenders[at].name;
            let failed = |e| format!("the session {name:?} {e}");
            self.drive(at, step, next, &trials).map_err(failed)?;
        }
        for lazy in &mut self.lazy {
            let name = lazy.name;
            let failed = |e| format!("the session {name:?} {e}");
            let commits = (self.tip, next);
            let driven = lazy.drive(&self.arena, &self.model, &self.evidence, commits, step);
            driven.map_err(failed)?;
        }
        let before = self.model.clone();
        if is_cycle {
            self.stats.cycles += 1;
        } else {
            self.evidence.apply(&mut self.model, &step.change);
            self.applied.push((step.change.clone(), next));
            self.tip = next;
        }
        self.stats.steps += 1;
        self.compare(&before)
    }
    /// Do to one contender what a step says.
    fn drive(&mut self, at: usize, step: &Step, next: Pin, trials: &[Trial<'_>]) -> Outcome<()> {
        let Self {
            arena,
            contenders,
            model,
            stats,
            ..
        } = self;
        let contender = &mut contenders[at];
        let (now, after) = (arena.graph(self.tip)?, arena.graph(next)?);
        let is_cycle = matches!(step.change, Change::Cycle(_));
        if contender.is_attacked && !trials.is_empty() {
            let before = capture(&contender.session, model);
            let tried = contender.session.probe(|probe| {
                for trial in trials {
                    let (now, next) = (arena.graph(trial.now)?, arena.graph(trial.next)?);
                    let change = trial.change;
                    match (act!(probe, &now, &next, change), change) {
                        (Err(Refusal::Cycle), Change::Cycle(_)) | (Ok(_), Change::Revise(_)) => {}
                        (Ok(_), Change::Cycle(_)) => {
                            return Err(format!("{CYCLE_ACCEPTED} in a probe"))
                        }
                        (Ok(_), _) => {}
                        (Err(e), _) => {
                            return Err(format!("refused in a probe to {change}: {e:?}"))
                        }
                    }
                }
                Ok(())
            });
            tried?;
            stats.trials.probes += 1;
            contender.is_as(&before, model, "a probe")?;
        }
        let attack = match (contender.is_attacked, step.attack, is_cycle) {
            (false, ..) | (_, Attack::Lazy(_), true) => Attack::Nothing,
            (true, attack, _) => attack,
        };
        let graphs = (&now, &after);
        let done = contender.attempt(model, graphs, &step.change, attack, &mut stats.trials)?;
        match (done, is_cycle) {
            (Ok(()), false) | (Err(Refusal::Cycle), true) => {}
            (Ok(()), true) => return Err(CYCLE_ACCEPTED.into()),
            (Err(refusal), _) => return Err(format!("refused to {}: {refusal:?}", step.change)),
        }
        let follows = if is_cycle { &now } else { &after };
        if let (true, Some(capacity)) = (contender.restarts, step.restart) {
            contender.restart(&arena.store, follows, capacity)?;
            stats.trials.restarts += 1;
        }
        match contender.skips && step.again {
            true => contender.skip(follows),
            false => Ok(()),
        }
    }
    /// A session that makes every change of the history again, computing only
    /// at the end.
    fn replay(&self) -> Outcome<Session<Ops>> {
        let limits = Options {
            operations: OPERATIONS,
            evaluation: Evaluation::OnDemand,
            ..Options::DEFAULT
        };
        let mut tip = self.arena.first();
        let ops = Ops { all_history: false };
        let mut cold = Session::new(ops, &self.arena.graph(tip)?, limits).map_err(during(BEGIN))?;
        for (change, pin) in &self.applied {
            let (now, next) = (self.arena.graph(tip)?, self.arena.graph(*pin)?);
            act!(cold, &now, &next, change).map_err(during(REPLAY))?;
            tip = *pin;
        }
        cold.settle(&self.arena.graph(tip)?)
            .map_err(during(REPLAY))?;
        cold.change_options(|options| options.evaluation = Evaluation::Eager);
        Ok(cold)
    }
    /// A session that never saw a revision: it starts on the last commit, is
    /// given the evidence as it stands now, and lets every use depend on
    /// history.
    fn net(&self) -> Outcome<Session<Ops>> {
        let limits = Options {
            operations: OPERATIONS,
            evaluation: Evaluation::OnDemand,
            ..Options::DEFAULT
        };
        let graph = self.arena.graph(self.tip)?;
        let ops = Ops { all_history: true };
        let mut net = Session::new(ops, &graph, limits).map_err(during(BEGIN))?;
        for values in &self.evidence.observed {
            let values = values.iter().map(|(node, value)| (*node, *value));
            net.observe(&graph, values).map_err(during(SUPPLY))?;
        }
        for (tick, node) in &self.evidence.withdrawn {
            net.withdraw(&graph, *tick, *node).map_err(during(SUPPLY))?;
        }
        for ((tick, node), value) in &self.evidence.replaced {
            let replaced = net.intervene(&graph, *tick, *node, Some(*value));
            replaced.map_err(during(SUPPLY))?;
        }
        net.settle(&graph).map_err(during(SUPPLY))?;
        net.change_options(|options| options.evaluation = Evaluation::Eager);
        Ok(net)
    }
    /// Compare every contender at every tick and occurrence.
    fn compare(&mut self, before: &Model) -> Outcome<()> {
        let (cold, net) = (self.replay()?, self.net()?);
        let cold_view = capture(&cold, &self.model);
        let histories = |place: Place| cold_view.held.get(&place)?.provenance;
        let plain = Plain::new(&self.model, &self.evidence, &histories).all();
        let mut differ: Vec<Differ> = vec![];
        differ.extend(against_plain(&plain, &self.evidence, COLD, &cold_view));
        differ.extend(unsound(COLD, &cold_view));
        let net_view = capture(&net, &self.model);
        differ.extend(against_cold(
            &cold_view,
            NET,
            &net_view,
            Provenance::IsCause,
        ));
        let graph = self.arena.graph(self.tip)?;
        for contender in &mut self.contenders {
            let view = capture(&contender.session, &self.model);
            let rule = match contender.skips {
                true => Provenance::Skipped,
                false => Provenance::Kept,
            };
            differ.extend(against_cold(&cold_view, contender.name, &view, rule));
            differ.extend(unsound(contender.name, &view));
            if contender.skips {
                let mut found = BTreeMap::new();
                for (tick, node) in view.held.keys() {
                    let worked_out = contender.session.find_provenance(&graph, *tick, *node);
                    let failed =
                        |e| format!("the session {:?} {}", contender.name, during(FIND)(e));
                    found.insert((*tick, *node), worked_out.map_err(failed)?);
                }
                differ.extend(found_against(&cold_view, contender.name, &found));
                let unkept = view.held.values().filter(|held| held.provenance.is_none());
                self.stats.unkept += unkept.count() as u64;
            }
        }
        for lazy in &mut self.lazy {
            differ.extend(lazy.differences(&cold_view, &plain, &self.model));
        }
        let compared = self.contenders.len() + [PLAIN_TOO, COLD, NET].len();
        self.stats.places += (plain.len() * compared) as u64;
        let pending = plain
            .values()
            .filter(|stand| matches!(stand, Stand::Pending(_)));
        self.stats.pending += pending.count() as u64;
        differ.sort();
        let explained = differ.first().map(|first| {
            let here = differ
                .iter()
                .filter(|d| (d.tick, d.node) == (first.tick, first.node));
            let all: Vec<String> = here.map(|d| format!("\n  {}", d.what)).collect();
            self.explain(first, &all.concat(), &cold_view, [&cold, &net], &plain)
        });
        self.cover(before, plain);
        explained.map_or(Ok(()), Err)
    }
    /// Count what the history happened to contain.
    fn cover(&mut self, before: &Model, plain: BTreeMap<Place, Stand>) {
        self.stats.shape.count(before, &self.model);
        let nowhere = |_: Place| None;
        let run = |model: &Model| Plain::new(model, &self.evidence, &nowhere).all();
        if *before != self.model {
            let is_silent = !self.last.is_empty()
                && self
                    .last
                    .iter()
                    .all(|(place, stand)| plain.get(place) == Some(stand));
            self.stats.silent += u64::from(is_silent);
            self.silent = is_silent.then(|| before.clone());
        } else if let Some(old) = &self.silent {
            let (old, new) = (run(old), run(&self.model));
            if old
                .iter()
                .any(|(place, stand)| new.get(place) != Some(stand))
            {
                self.stats.later += 1;
                self.silent = None;
            }
        }
        let ticks = self.evidence.ticks();
        let values = |node: &u64| {
            (0..ticks)
                .map(|tick| plain.get(&(tick, *node)).cloned())
                .collect::<Vec<_>>()
        };
        let mut rows: Vec<_> = self.model.nodes.keys().map(values).collect();
        let count = rows.len();
        rows.sort();
        rows.dedup();
        self.stats.equals += u64::from(ticks > 1 && rows.len() < count);
        self.last = plain;
    }
    /// Say where contenders differ first, and what each of them sees there.
    fn explain(
        &self,
        first: &Differ,
        all: &str,
        cold_view: &View,
        [cold, net]: [&Session<Ops>; 2],
        plain: &BTreeMap<Place, Stand>,
    ) -> String {
        let place = |part: Option<u64>| part.map_or("none".into(), |part| part.to_string());
        let (tick, node) = (place(first.tick), place(first.node));
        let mut out = format!("first divergence: tick {tick}, occurrence {node}:{all}");
        let ran_on = first
            .tick
            .and_then(|tick| *cold_view.ran_on.get(tick as usize)?);
        let commit = ran_on.unwrap_or(self.tip);
        let number = self.arena.number(&commit).unwrap_or(0);
        let (hex, changes) = (short(&commit), self.applied.len());
        out += &format!("\nrevision: commit {hex}, the {number}. commit of this history, after {changes} changes");
        let (Some(tick), Some(node)) = (first.tick, first.node) else {
            return out;
        };
        let Ok(graph) = self.arena.graph(commit) else {
            return out;
        };
        let at = (tick, node);
        out += &format!("\ninputs and dependencies of occurrence {node} at tick {tick}, as each contender sees them:\n");
        out += &seen_plainly(&self.model, &self.evidence, plain, at);
        let sessions = self.contenders.iter().map(|c| (c.name, &c.session));
        let sessions = sessions.chain(self.lazy.iter().map(|lazy| (lazy.name, lazy.session())));
        for (name, session) in [(COLD, cold), (NET, net)].into_iter().chain(sessions) {
            out += "\n";
            out += &seen_by(name, session, &graph, at);
        }
        out
    }
    /// Let the engine look for wrong results itself at the end of a history.
    fn audit(&mut self) -> Outcome<()> {
        let graph = self.arena.graph(self.tip)?;
        let ticks = self.evidence.ticks();
        for contender in &mut self.contenders {
            let failed = |e| format!("the session {:?} {}", contender.name, during(CHECK)(e));
            let wrong = contender.session.check(&graph, 0..ticks).map_err(failed)?;
            if !wrong.is_empty() {
                let name = contender.name;
                return Err(format!(
                    "Session::check finds wrong results in {name:?}: {wrong:?}"
                ));
            }
        }
        let cold = capture(&self.replay()?, &self.model);
        for lazy in &mut self.lazy {
            let name = lazy.name;
            let rule = match name == ON_DEMAND {
                true => Provenance::Kept,
                false => Provenance::Skipped,
            };
            let failed = |e| format!("the session {name:?} {e}");
            let session = lazy.settle(&graph).map_err(failed)?;
            if let Some(found) = against_cold(&cold, name, &capture(session, &self.model), rule) {
                return Err(format!("{LAST}: {found}"));
            }
            let wrong = session.check(&graph, 0..ticks).map_err(during(CHECK))?;
            if !wrong.is_empty() {
                return Err(format!(
                    "{LAST}, Session::check finds wrong results in {name:?}: {wrong:?}"
                ));
            }
        }
        Ok(())
    }
}
const PLAIN_TOO: &str = crate::view::PLAIN;

fn said(panic: Box<dyn Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
    text.unwrap_or_else(|| UNKNOWN_PANIC.into())
}
/// Run a history. A panic of the engine fails it like a difference does.
pub fn run(seed: u64, first: &Model, steps: &[Step]) -> Result<Stats, Failure> {
    let failed = |message| Failure {
        step: steps.len().saturating_sub(1),
        message,
    };
    let all = || Run::new(seed, first).map_err(failed)?.all(steps);
    let caught = catch_unwind(AssertUnwindSafe(all));
    caught.unwrap_or_else(|panic| Err(failed(format!("panicked: {}", said(panic)))))
}
/// Make a failing history smaller: leave out steps, then what was done to the
/// sessions around each step, as long as it still fails somehow.
pub fn shrink(
    seed: u64,
    first: &Model,
    steps: &[Step],
    failure: Failure,
    tries: usize,
) -> (Vec<Step>, Failure) {
    let mut steps = steps[..=failure.step.min(steps.len().saturating_sub(1))].to_vec();
    let (mut failure, mut left) = (failure, tries);
    let fails = |candidate: &[Step], left: &mut usize| {
        *left = left.saturating_sub(1);
        match *left {
            0 => None,
            _ => run(seed, first, candidate).err(),
        }
    };
    let mut at = steps.len();
    while at > 0 && left > 0 {
        at -= 1;
        let mut without = steps.clone();
        without.remove(at);
        if let Some(found) = fails(&without, &mut left) {
            (steps, failure) = (without, found);
        }
    }
    let plainer: [fn(&mut Step); 6] = [
        |step| step.unasked = Unasked::default(),
        |step| step.probes.clear(),
        |step| step.attack = Attack::Nothing,
        |step| step.restart = None,
        |step| step.again = false,
        |step| step.fine = false,
    ];
    for at in 0..steps.len() {
        for plainer in plainer {
            let mut simpler = steps.clone();
            plainer(&mut simpler[at]);
            if simpler[at] == steps[at] {
                continue;
            }
            if let Some(found) = fails(&simpler, &mut left) {
                (steps, failure) = (simpler, found);
            }
        }
    }
    (steps, failure)
}
