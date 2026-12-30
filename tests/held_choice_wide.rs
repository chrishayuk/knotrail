#![cfg(all(feature = "compute", feature = "sqlite"))]
//! No limit on what a session or an evolution holds changes what it says, if operations choose
//! what they read. Here with everything that can happen in between: saves, openings under other
//! limits, evidence that was let go of, and learning again. See `held_choice` for the rest.
#[path = "learning/chooses.rs"]
mod chooses;
#[allow(dead_code)]
mod learning;
#[path = "random/xorshift_high.rs"]
mod random;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use chooses::Chooses;
use knotrail::{compute::*, ordered2::*, Id, Pin};
use learning::{base, Blown, Toy, LIMITS};
use random::Random;
use scratch::Scratch;
use std::sync::Arc;

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
const HELD: [u64; 5] = [1, 2, 3, 7, u64::MAX];

struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
fn drifting(values: u64, drift: f64) -> Chooses {
    Chooses(
        Toy {
            values,
            ..Toy::default()
        },
        drift,
    )
}
fn ops(values: u64) -> Chooses {
    drifting(values, 0.0)
}
fn mixed(seed: u64) -> u64 {
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}
fn values_of(seed: u64) -> u64 {
    [0, u64::MAX, mixed(seed)][seed as usize % 3]
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Observe(f64, f64),
    Replace(u64, Id, Option<f64>),
    Withdraw(u64, Id),
    Reinstate(u64, Id),
    /// Move to the other graph.
    Move,
    /// Somebody else is found to be wrong, so an evolution learns everything again. A session
    /// computes what is in doubt.
    LearnAgain,
}
use Step::*;

fn draw(random: &mut Random, ticks: u64) -> Step {
    let mut next = |most: u64| random.draw() % most;
    let [one, two] = [next(24), next(24)].map(|value| value as f64 / 8.0);
    let (tick, node, source) = (next(ticks.max(1)), 1 + next(8), 1 + next(2));
    match next(25) {
        _ if ticks == 0 => Observe(one, two),
        0..=13 => Observe(one, two),
        14..=16 => Replace(tick, node, Some(one)),
        17 => Replace(tick, node, None),
        18 | 19 => Withdraw(tick, source),
        20 | 21 => Reinstate(tick, source),
        22 => Move,
        _ => LearnAgain,
    }
}
fn commits(e: &Evolution<Chooses>) -> Vec<Pin> {
    let session = e.session();
    let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ran.chain([session.revision()]).collect()
}
struct Learned {
    _scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
    bases: [Pin; 2],
    values: u64,
    options: Options,
    /// How many others were found to be wrong.
    others: u32,
    e: Evolution<Chooses>,
}
impl Learned {
    fn new(values: u64, options: Options) -> Self {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let bases = [("one", 0.0), ("two", 0.25)].map(|(name, extra)| {
            let commit = commit(&store, &[], &base(extra)).unwrap();
            repo.publish(name, &commit, &[]).unwrap();
            commit.admit(&mut store).unwrap()
        });
        let graph = Graph::open(&store, bases[0]).unwrap();
        let e = Evolution::new(ops(values), &graph, options.clone()).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        Self {
            _scratch: scratch,
            repo,
            store,
            sessions,
            bases,
            values,
            options,
            others: 0,
            e,
        }
    }
    fn take(&mut self, step: Step) -> Result<(), Refusal<Blown>> {
        let (e, store) = (&mut self.e, &mut self.store);
        let done = match step {
            Observe(one, two) => e.observe(store, [(1, one), (2, two)]),
            Replace(tick, node, value) => e.intervene(store, tick, node, value),
            Withdraw(tick, node) => e.withdraw(store, tick, node),
            Reinstate(tick, node) => e.reinstate(store, tick, node),
            Move => e.rebase(store, self.bases[1]),
            LearnAgain => return Ok(()),
        };
        done.map(drop)
    }
    /// Another evolution is found to be wrong, and this one learns all of it again, with at most
    /// so many operations in a call. Returns how many ticks were done after each call, and what
    /// it was charged.
    fn learn_again(&mut self, most: u64) -> Vec<(u64, Work)> {
        self.save();
        self.others += 1;
        let (name, sessions) = (format!("wrong {}", self.others), self.sessions.clone());
        let (repo, store) = (&mut self.repo, &mut self.store);
        let graph = Graph::open(store, self.bases[0]).unwrap();
        let wrong = drifting(self.values, 0.125);
        let mut one = Evolution::new(wrong, &graph, LIMITS).unwrap();
        one.observe(store, [(1, self.others as f64 + 0.0625)])
            .unwrap();
        sessions.save_evolution(repo, &name, &mut one).unwrap();
        let made = one.checkpoint(store, &Bits).unwrap();
        let saved = sessions.save_evolution_checkpoint(repo, &name, &mut one, &made);
        saved.unwrap();
        let log = sessions.log(repo, &name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let mut beside = repo.load(Verify::OnRead).unwrap();
        let (right, free) = (ops(self.values), Budget::UNLIMITED);
        let receipt = log.verify_evolution(entry, right, &Bits, &mut beside, LIMITS, free);
        assert_eq!(one.admit(&receipt.unwrap()), Ok(true));
        sessions.save_evolution(repo, &name, &mut one).unwrap();

        self.reopen(self.options.held_ticks);
        assert_eq!(self.e.trust(), Trust::Doubtful);
        let (mut calls, mut most, mut ticks) = (vec![], most, 0);
        loop {
            self.e
                .change_options(|to| to.budget.logical.operations = most);
            let done = self.e.learn_again(&mut self.store);
            if let Ok(relearned) = &done {
                ticks = relearned.done;
            }
            calls.push((ticks, self.e.session().spent().logical));
            match done {
                Ok(relearned) if relearned.is_complete() => break,
                Ok(_) => {}
                Err(Refusal::NoProgress { .. }) => most *= 2,
                Err(refusal) => panic!("{refusal:?}"),
            }
        }
        self.e.change_options(|to| to.budget = Budget::UNLIMITED);
        self.save();
        assert_eq!(self.e.trust(), Trust::Unquestioned);
        calls
    }
    fn save(&mut self) {
        let sessions = self.sessions.clone();
        sessions
            .save_evolution(&mut self.repo, NAME, &mut self.e)
            .unwrap();
    }
    fn reopen(&mut self, held_ticks: u64) {
        self.options.held_ticks = held_ticks;
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (ops, options) = (ops(self.values), self.options.clone());
        let sessions = self.sessions.clone();
        let e = sessions.open_evolution(&self.repo, NAME, ops, &mut self.store, options);
        self.e = e.unwrap().unwrap();
    }
}
#[test]
fn no_limit_and_no_opening_changes_a_graph() {
    let (mut corrections, mut again, mut opened) = (0, 0, 0);
    for seed in 1..=40u64 {
        for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
            let with = |held_ticks, held_evidence| Options {
                held_ticks,
                held_evidence,
                evaluation,
                ..LIMITS
            };
            let values = values_of(seed);
            let mut free = Learned::new(values, with(u64::MAX, usize::MAX));
            let limits = [(1, 0), (1, usize::MAX), (3, 0), (u64::MAX, 0)];
            let mut limited = limits.map(|(ticks, bytes)| Learned::new(values, with(ticks, bytes)));
            let mut random = Random(mixed(seed) ^ 0x51);
            for number in 0..24 {
                let step = draw(&mut random, free.e.session().ticks());
                let after = random.draw();
                let done = free.take(step);
                corrections += u64::from(done.is_ok() && !matches!(step, Observe(..)));
                for (limit, one) in limits.iter().zip(&mut limited) {
                    let case = format!("seed {seed}, {evaluation:?}, {limit:?}, {number} {step:?}");
                    assert_eq!(one.take(step), done, "{case}");
                    assert_eq!(commits(&one.e), commits(&free.e), "{case}");
                    if let LearnAgain = step {
                        one.learn_again(u64::MAX);
                        again += 1;
                    }
                    if after.is_multiple_of(3) {
                        one.save();
                    }
                    if after.is_multiple_of(9) {
                        one.reopen(HELD[(after / 9) as usize % HELD.len()]);
                        opened += 1;
                    }
                    assert_eq!(commits(&one.e), commits(&free.e), "{case}, saved");
                }
            }
        }
    }
    println!("{corrections} corrections, {again} again, {opened} opened");
    assert!(corrections > 400 && again > 300 && opened > 700);
}
/// With a limit on held ticks, learning again is charged as without it, call by call, unless a
/// budget for logical work ends a call within a tick. **Then the limit makes a difference:** what
/// the call had paid for in that tick stays, and without a limit it is paid for again. A session
/// with a limit is as far after each call or further. All calls together can cost less, or a
/// little more, since the calls end at other places.
#[test]
fn learning_again_falls_behind_under_no_limit() {
    let (mut again, mut ahead) = (0, 0);
    for seed in 1..=40u64 {
        for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
            let mut all = [u64::MAX, 1, 3].map(|held_ticks| {
                let options = Options {
                    held_ticks,
                    evaluation,
                    ..LIMITS
                };
                Learned::new(values_of(seed), options)
            });
            let mut random = Random(mixed(seed) ^ 0x51);
            for number in 0..20 {
                let step = draw(&mut random, all[0].e.session().ticks());
                let most = [u64::MAX, 8, 40][random.draw() as usize % 3];
                let case = format!("seed {seed}, {evaluation:?}, {number} {step:?}, {most}");
                let LearnAgain = step else {
                    let done = all.each_mut().map(|one| one.take(step));
                    assert!(done.iter().all(|one| *one == done[0]), "{case}");
                    continue;
                };
                let [free, limited @ ..] = all.each_mut().map(|one| one.learn_again(most));
                for one in limited {
                    again += 1;
                    if most == u64::MAX {
                        assert_eq!(one, free, "{case}");
                    }
                    assert!(one.len() <= free.len(), "{case}: {one:?} {free:?}");
                    let mut both = one.iter().zip(&free);
                    assert!(
                        both.all(|(one, free)| one.0 >= free.0),
                        "{case}: {one:?} {free:?}"
                    );
                    let mut both = one.iter().zip(&free);
                    ahead += usize::from(both.any(|(one, free)| one.0 > free.0));
                }
                assert!(
                    all.iter().all(|one| commits(&one.e) == commits(&all[0].e)),
                    "{case}"
                );
            }
        }
    }
    println!("{again} again, {ahead} further in a call");
    assert!(again > 100 && ahead > 0, "{again} {ahead}");
}
/// The same call on a session and on a probe.
macro_rules! take {
    ($to:expr, $graph:expr, $step:expr) => {
        match $step {
            Observe(one, two) => $to.observe($graph, [(1, one), (2, two)]),
            Replace(tick, node, value) => $to.intervene($graph, tick, node, value),
            Withdraw(tick, node) => $to.withdraw($graph, tick, node),
            Reinstate(tick, node) => $to.reinstate($graph, tick, node),
            Move => $to.revise($graph),
            LearnAgain => $to.settle($graph),
        }
    };
}
/// Where a session is saved. Each has a repository of its own, or one would take from it what
/// another one with a wider limit computed.
struct Kept {
    _scratch: Scratch,
    repo: Repository,
    sessions: Arc<Sessions<Bits>>,
}
impl Kept {
    fn new(commits: &[Commit]) -> Self {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        // The third one is a merge and goes on from the first.
        for (number, commit) in commits.iter().enumerate() {
            repo.publish(&format!("base {}", number % 2), commit, &[])
                .unwrap();
        }
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        Self {
            _scratch: scratch,
            repo,
            sessions,
        }
    }
    /// Save a session and go on with what that kept.
    fn reopen(&mut self, session: &mut Session<Chooses>, values: u64, store: &Store<'_>) {
        let options = session.options().clone();
        self.sessions.save(&mut self.repo, NAME, session).unwrap();
        let opened = self
            .sessions
            .open(&self.repo, NAME, ops(values), store, options);
        *session = opened.unwrap().unwrap();
    }
}
/// What a session says of these occurrences at a tick.
fn said(session: &Session<Chooses>, tick: u64, of: &[Id]) -> Vec<(Option<String>, Option<Pin>)> {
    let status = |id| session.status(tick, id).map(|status| format!("{status:?}"));
    of.iter()
        .map(|id| (status(*id), session.cause(tick, *id)))
        .collect()
}
/// A session that learns nothing, and what it says of every occurrence and is charged. Some
/// have several workers, one of the graphs is a merge, and results are released by hand. Steps
/// are tried in a probe before, and some of the sessions are saved and opened in between.
#[test]
fn no_limit_changes_a_result() {
    let (mut asked, mut behind, mut released) = (0, 0, 0);
    let (mut probed, mut opened) = (0, 0);
    for seed in 1..=150u64 {
        for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
            let mut store = Store::new();
            let mut commits = vec![];
            let mut graphs = [Pin::default(); 3];
            for (number, extra) in [0.0, 0.25, 0.5].into_iter().enumerate() {
                let parents = if number == 2 { &graphs[..2] } else { &[] };
                let next = commit(&store, parents, &base(extra)).unwrap();
                commits.push(next.clone());
                graphs[number] = next.admit(&mut store).unwrap();
            }
            let graphs = graphs.map(|pin| Graph::open(&store, pin).unwrap());
            let mut at = 0;
            let held = [(u64::MAX, 1), (1, 1), (1, 4), (2, 1), (3, 4), (7, 1)];
            let mut all = held.map(|(held_ticks, workers)| {
                let options = Options {
                    held_ticks,
                    workers,
                    evaluation,
                    ..LIMITS
                };
                let mut session = Session::new(ops(values_of(seed)), &graphs[0], options).unwrap();
                if seed % 2 == 0 {
                    session.skip_provenance(&graphs[0]).unwrap();
                }
                session
            });
            let mut kept = match seed % 10 {
                0 => Vec::from_iter(held.iter().map(|_| Kept::new(&commits))),
                _ => vec![],
            };
            let mut random = Random(mixed(seed) ^ 0x77);
            for number in 0..30 {
                let step = draw(&mut random, all[0].ticks());
                if let Move = step {
                    at = (at + 1) % graphs.len();
                }
                let graph = &graphs[at];
                let case = format!("seed {seed}, {evaluation:?}, {number} {step:?}");
                if random.draw().is_multiple_of(4) {
                    let tick = random.draw() % all[0].ticks().max(1);
                    let tried = all.each_mut().map(|session| {
                        session.probe(|probe| {
                            let done = take!(probe, graph, step).map(drop);
                            if tick >= probe.ticks() {
                                return (done, vec![]);
                            }
                            probe.demand(graph, tick, 1..=8).unwrap();
                            (done, said(probe, tick, &[1, 2, 3, 4, 5, 6, 7, 8]))
                        })
                    });
                    probed += 1;
                    for (one, held) in tried.iter().zip(&held) {
                        assert_eq!(*one, tried[0], "{case}, held {held:?}, probe at {tick}");
                    }
                }
                let done = all.each_mut().map(|session| {
                    let done = take!(session, graph, step);
                    let work = session.spent().logical;
                    done.map(|_| work)
                });
                if random.draw().is_multiple_of(5) {
                    for (session, kept) in all.iter_mut().zip(&mut kept) {
                        kept.reopen(session, values_of(seed), &store);
                        opened += 1;
                    }
                }
                let ticks = all[0].ticks();
                if ticks > 0 && random.draw().is_multiple_of(6) {
                    let tick = random.draw() % ticks;
                    let done = all
                        .each_mut()
                        .map(|session| session.release(graph, tick).map(|_| ()));
                    assert!(done.iter().all(|one| *one == done[0]), "{case}: {done:?}");
                    released += u64::from(done[0].is_ok());
                }
                let tick = random.draw() % ticks.max(1);
                let wanted: Vec<Id> = (1..=8)
                    .filter(|_| !random.draw().is_multiple_of(3))
                    .collect();
                let said = all.each_mut().map(|session| {
                    if ticks == 0 {
                        return vec![];
                    }
                    behind += u64::from(tick < session.held_from());
                    session.demand(graph, tick, wanted.iter().copied()).unwrap();
                    said(session, tick, &wanted)
                });
                asked += wanted.len();
                for (one, held) in (1..all.len()).zip(&held[1..]) {
                    assert_eq!(done[one], done[0], "{case}, held {held:?}");
                    assert_eq!(said[one], said[0], "{case}, held {held:?}, tick {tick}");
                }
            }
        }
    }
    println!("{asked} asked, {behind} behind what is held, {released} released, {probed} probed, {opened} opened");
    assert!(asked > 10_000 && behind > 5_000 && released > 500);
    assert!(probed > 1_000 && opened > 800);
}
