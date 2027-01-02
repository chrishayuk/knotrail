#![cfg(feature = "compute")]
//! **What a limit on held ticks makes a call restore.** An operation that chooses what it
//! reads can choose a result that is no longer held and that nobody could foresee.
use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use std::{
    collections::BTreeSet,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicU8, Ordering::SeqCst},
        Mutex,
    },
};

struct Random(u64);
impl Random {
    fn draw(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 20
    }
}
const NODES: Id = 12;
const LONGEST: u64 = 7;
/// What ran, by its occurrence, which declaration of it that was, and all that it read.
type Runs = BTreeSet<(Id, u64, Vec<u64>)>;
/// The delay of a use is its port. One with an odd ID is read only if what else was read
/// says so.
#[derive(Default)]
struct Chooses {
    /// If somebody wants to know.
    ran: Option<Mutex<Runs>>,
}
impl Operations for Chooses {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        edge.port.into()
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.id % 2 == 1
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        let sum = read.fold(call.observed.copied().unwrap_or(3), |sum, x| {
            sum.wrapping_mul(31).wrapping_add(*x)
        });
        let some = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        let ids = some.map(|input| input.edge.id);
        Ok(ids.filter(|id| (sum >> (id % 13)) & 1 == 1).collect())
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        if let Some(ran) = &self.ran {
            let all = read.clone().chain(call.observed).copied().collect();
            let (id, record) = (call.node.id, &call.node.record);
            ran.lock().unwrap().insert((id, record.origin, all));
        }
        let which = 100 * (call.node.record.origin - 1) + call.node.id;
        let sum = read.fold(which, |sum, x| sum.wrapping_mul(31).wrapping_add(*x));
        Ok(sum.wrapping_add(call.observed.copied().unwrap_or(0)))
    }
}
/// So that an input can have a higher ID than who reads it.
fn id_of(position: u64) -> Id {
    position * 7 % (NODES + 1)
}
fn body(label: &str) -> Body {
    Body::new(label, 1, &[]).unwrap()
}
fn random_graph(r: &mut Random) -> (Store<'static>, Pin) {
    let mut edits: Vec<_> = (1..=NODES)
        .map(|id| Edit::PutNode(id, body("Sum")))
        .collect();
    for position in 1..=NODES {
        let id = id_of(position);
        let uses = (0..r.draw() % 4).filter_map(|slot| {
            let back = r.draw() % (LONGEST + 1);
            // Within a tick only what comes before it, so that there is no loop.
            let targets = if back == 0 { position - 1 } else { NODES };
            (targets > 0).then(|| EdgeDecl {
                id: 100 * id + slot,
                target: id_of(1 + r.draw() % targets),
                port: back as _,
                weight: 1.0,
                body: body("READS"),
            })
        });
        edits.push(Edit::SetRow(id, uses.collect()));
    }
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    (store, first)
}
fn observed(graph: &Graph<'_>, seed: u64, ticks: u64, options: Options) -> Session<Chooses> {
    let mut r = Random(seed);
    let mut session = Session::new(Chooses::default(), graph, options).unwrap();
    for _ in 0..ticks {
        let seen: Vec<_> = (1..=NODES).map(|id| (id, r.draw())).collect();
        session.observe(graph, seen).unwrap();
    }
    session
}
const HISTORIES: [u64; 4] = [10, 30, 100, 300];
const GRAPHS: u64 = 60;
/// For each history the graphs, and what both the session without a limit and the one with
/// it spend for this.
fn both(
    held_before: u64,
    run: impl Fn(&mut Session<Chooses>, &Graph<'_>),
) -> Vec<(u64, Vec<[Spent; 2]>)> {
    let of = |ticks| {
        let graphs = (1..=GRAPHS).map(|seed| {
            let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
            let (store, first) = random_graph(&mut r);
            let graph = Graph::open(&store, first).unwrap();
            let seed = r.draw();
            let schedule = [Schedule::Waves, Schedule::OneByOne][(seed % 2) as usize];
            let done = [u64::MAX, held_before].map(|held_ticks| {
                let options = Options {
                    held_ticks,
                    schedule,
                    ..Options::DEFAULT
                };
                let mut session = observed(&graph, seed, ticks, options);
                run(&mut session, &graph);
                let last = (1..=NODES).map(|id| session.value(ticks - 1, id).copied());
                (last.collect::<Vec<_>>(), session.spent())
            });
            assert_eq!(done[0].0, done[1].0, "{ticks} ticks, {seed}");
            assert_eq!(
                done[0].1.logical, done[1].1.logical,
                "{ticks} ticks, {seed}"
            );
            done.map(|(_, spent)| spent)
        });
        (ticks, graphs.collect())
    };
    HISTORIES.into_iter().map(of).collect()
}
fn show(name: &str, ticks: u64, spent: &[[Spent; 2]], of: impl Fn(&Spent) -> u64) -> [u64; 2] {
    let sorted = |at: usize| {
        let mut all: Vec<u64> = spent.iter().map(|both| of(&both[at])).collect();
        all.sort_unstable();
        all
    };
    let [whole, limited] = [sorted(0), sorted(1)];
    let (middle, last) = (whole.len() / 2, whole.len() - 1);
    println!(
        "{name}, {ticks} ticks: median {} most {}, without a limit {} and {}",
        limited[middle], limited[last], whole[middle], whole[last]
    );
    [limited[middle], limited[last]]
}
/// **Settling restores each result at most twice.** A window that begins again for each
/// result that somebody chooses would do so exponentially often.
#[test]
fn settling_restores_no_more_than_twice_what_is_lost() {
    let settle = |session: &mut Session<Chooses>, graph: &Graph<'_>| {
        session.change_options(|options| {
            if options.held_ticks == 0 {
                options.held_ticks = LONGEST + 2;
            }
        });
        session.settle(graph).unwrap();
    };
    for (ticks, spent) in both(0, settle) {
        let [_, most] = show("settling", ticks, &spent, |s| s.restoring.operations);
        assert!(most <= 2 * NODES * (ticks - LONGEST - 1), "{ticks}");
    }
}
/// The same for results that are in doubt after a change at the beginning, and that a demand
/// of the last tick needs.
#[test]
fn a_demand_for_what_is_in_doubt_grows_no_faster_than_the_history() {
    let demand = |session: &mut Session<Chooses>, graph: &Graph<'_>| {
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
        for id in 1..=NODES {
            session.intervene(graph, 1, id, Some(id * 77)).unwrap();
        }
        let last = session.ticks() - 1;
        session.demand(graph, last, 1..=NODES).unwrap();
    };
    for (ticks, spent) in both(LONGEST + 2, demand) {
        let all = |s: &Spent| s.restoring.operations + s.logical.operations;
        let [_, most] = show("on demand", ticks, &spent, all);
        assert!(most <= 4 * NODES * ticks, "{ticks}");
    }
}

/// What a demand of the last tick runs if nobody has asked for anything before, without a
/// limit and with one. The last number is how many operations it took in all.
fn first_demand(seed: u64, ticks: u64) -> [(Runs, u64); 2] {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
    let (store, first) = random_graph(&mut r);
    let graph = Graph::open(&store, first).unwrap();
    let seed = r.draw();
    let schedule = [Schedule::Waves, Schedule::OneByOne][(seed % 2) as usize];
    let done = [u64::MAX, LONGEST + 2].map(|held_ticks| {
        let options = Options {
            held_ticks,
            schedule,
            evaluation: Evaluation::OnDemand,
            ..Options::DEFAULT
        };
        let ops = Chooses {
            ran: Some(Mutex::default()),
        };
        let mut session = Session::new(ops, &graph, options).unwrap();
        let mut r = Random(seed);
        for _ in 0..ticks {
            let seen: Vec<_> = (1..=NODES).map(|id| (id, r.draw())).collect();
            session.observe(&graph, seen).unwrap();
        }
        // These need not run, so they can be taken in beforehand, and nothing else can.
        for id in (1..=NODES).filter(|id| (seed >> id) % 2 == 1) {
            let tick = (seed >> 20) % 4;
            session.intervene(&graph, tick, id, Some(id * 77)).unwrap();
        }
        session.demand(&graph, ticks - 1, 1..=NODES).unwrap();
        let last = (1..=NODES).map(|id| session.value(ticks - 1, id).copied());
        let last: Vec<_> = last.collect();
        let spent = session.spent();
        let ran = session.operations().ran.as_ref().unwrap();
        let ran = std::mem::take(&mut *ran.lock().unwrap());
        let all = spent.logical.operations + spent.restoring.operations;
        (last, spent.logical, (ran, all))
    });
    assert_eq!(done[0].0, done[1].0, "{ticks} ticks, {seed}");
    assert_eq!(done[0].1, done[1].1, "{ticks} ticks, {seed}");
    done.map(|(_, _, ran)| ran)
}
/// **What nobody has asked for does not run early.** Results are taken in beforehand only
/// where there was one.
#[test]
fn a_demand_runs_nothing_for_the_first_time_that_it_does_not_need() {
    for (ticks, seed) in [10, 20, 30]
        .into_iter()
        .flat_map(|t| (1..=GRAPHS).map(move |s| (t, s)))
    {
        let [whole, limited] = first_demand(seed, ticks);
        assert!(whole.0 == limited.0, "{ticks} ticks, {seed}");
    }
}
#[test]
#[ignore = "measures"]
fn measure_a_first_demand() {
    for ticks in [10, 20, 30, 40, 50, 60] {
        let mut all: Vec<_> = (1..=GRAPHS)
            .map(|seed| first_demand(seed, ticks).map(|(_, all)| all))
            .collect();
        all.sort_unstable_by_key(|both| both[1]);
        let (middle, last) = (all[all.len() / 2], all[all.len() - 1]);
        println!("first demand, {ticks} ticks: median {middle:?} most {last:?}");
    }
}
/// **Nor does another operation that takes its place.** That the one before has run says
/// nothing of it. Also not of ticks that a rebase leaves out, or if it is taken back.
#[test]
fn a_new_operation_runs_nowhere_that_it_is_not_needed() {
    const TICKS: u64 = 30;
    for seed in 1..=2 * GRAPHS {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
        let (mut store, first) = random_graph(&mut r);
        let anew: Vec<_> = (1..=NODES)
            .filter(|id| (seed >> (id % 6)) & 1 == 1)
            .collect();
        let edits = anew
            .iter()
            .map(|id| Edit::PutNode(*id, Body::new("Sum", 2, &[]).unwrap()));
        let edits: Vec<_> = edits.collect();
        let second = commit(&store, &[first], &edits).unwrap();
        let second = second.admit(&mut store).unwrap();
        let (graph, other) = (
            Graph::open(&store, first).unwrap(),
            Graph::open(&store, second).unwrap(),
        );
        let (seed, from) = (r.draw(), r.draw() % TICKS);
        let done = [u64::MAX, LONGEST + 2].map(|held_ticks| {
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            let ops = Chooses {
                ran: Some(Mutex::default()),
            };
            let mut session = Session::new(ops, &graph, options).unwrap();
            let mut r = Random(seed);
            for _ in 0..TICKS {
                let seen: Vec<_> = (1..=NODES).map(|id| (id, r.draw())).collect();
                session.observe(&graph, seen).unwrap();
            }
            session.change_options(|options| options.evaluation = Evaluation::OnDemand);
            session.probe(|probe| {
                probe.revise(&other).unwrap();
                probe.demand(&other, TICKS - 1, 1..=NODES).unwrap();
            });
            let is_new = |session: &Session<Chooses>| {
                let ran = session.operations().ran.as_ref().unwrap();
                let ran = std::mem::take(&mut *ran.lock().unwrap());
                ran.into_iter().filter(|run| run.1 == 2).collect::<Runs>()
            };
            let mut ran = vec![is_new(&session)];
            session.revise_from(&other, from, None).unwrap();
            for id in 1..=NODES {
                session.intervene(&other, 1, id, Some(id * 77)).unwrap();
            }
            session.demand(&other, TICKS - 1, 1..=NODES).unwrap();
            ran.push(is_new(&session));
            let last = (1..=NODES).map(|id| session.value(TICKS - 1, id).copied());
            (last.collect::<Vec<_>>(), session.spent().logical, ran)
        });
        assert_eq!(done[0].0, done[1].0, "{seed}");
        assert_eq!(done[0].1, done[1].1, "{seed}");
        // It can be remembered from the probe, so not all need run again.
        for (whole, limited) in done[0].2.iter().zip(&done[1].2) {
            assert!(limited.is_subset(&(whole | &done[0].2[0])), "{seed}");
        }
    }
}
/// **Nothing of a probe is left when it ends,** also if it panics. With a limit a value that
/// it asked for is not held afterwards, and nobody may take it for one of the session.
#[test]
fn a_value_that_a_probe_asked_for_ends_with_it() {
    const TICKS: u64 = 20;
    for seed in 1..=GRAPHS {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
        let (store, first) = random_graph(&mut r);
        let graph = Graph::open(&store, first).unwrap();
        let seed = r.draw();
        let whole = observed(&graph, seed, TICKS, Options::DEFAULT);
        let options = Options {
            held_ticks: 2,
            ..Options::DEFAULT
        };
        let mut session = observed(&graph, seed, TICKS, options);
        for is_ended_by_panic in [false, true] {
            let tick = r.draw() % TICKS;
            session.demand(&graph, tick, 1..=NODES).unwrap();
            let run = || {
                session.probe(|probe| {
                    probe.intervene(&graph, tick, 1, Some(77)).unwrap();
                    probe.demand(&graph, tick, 1..=NODES).unwrap();
                    assert_eq!(probe.value(tick, 1), Some(&77));
                    assert!(!is_ended_by_panic, "on purpose");
                });
            };
            let done = catch_unwind(AssertUnwindSafe(run));
            assert_eq!(done.is_err(), is_ended_by_panic);
            for (tick, id) in (0..TICKS).flat_map(|tick| (1..=NODES).map(move |id| (tick, id))) {
                let (value, right) = (session.value(tick, id), whole.value(tick, id));
                assert!(value.is_none() || value == right, "{seed} {tick} {id}");
                assert!(value.is_some() || session.cause(tick, id).is_none());
                let is_lost = matches!(session.status(tick, id), Some(Status::Lost));
                assert_eq!(value.is_none(), is_lost, "{seed} {tick} {id}");
            }
        }
    }
}
/// **What is paid for is paid for once**, also if some of it had been taken in beforehand and
/// has left the window since. Where a value was supplied for a while, nobody can tell whether
/// the operation ran, so the call goes back for that as often as it needs one.
#[test]
fn what_was_taken_in_beforehand_is_charged_once() {
    const TICKS: u64 = 30;
    for seed in 1..=2 * GRAPHS {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
        let (store, first) = random_graph(&mut r);
        let graph = Graph::open(&store, first).unwrap();
        let seed = r.draw();
        let schedule = [Schedule::Waves, Schedule::OneByOne][(seed % 2) as usize];
        let done = [u64::MAX, LONGEST + 2].map(|held_ticks| {
            let options = Options {
                held_ticks,
                schedule,
                ..Options::DEFAULT
            };
            let mut session = observed(&graph, seed, TICKS, options);
            session.change_options(|options| options.evaluation = Evaluation::OnDemand);
            let mut r = Random(seed);
            for place in 0..TICKS * NODES {
                let (tick, id) = (place / NODES, 1 + place % NODES);
                if !r.draw().is_multiple_of(4) {
                    session.intervene(&graph, tick, id, Some(5)).unwrap();
                    session.intervene(&graph, tick, id, None).unwrap();
                }
            }
            for id in 1..=NODES {
                session.intervene(&graph, 1, id, Some(id * 77)).unwrap();
            }
            session.demand(&graph, TICKS - 1, 1..=NODES).unwrap();
            let last = (1..=NODES).map(|id| session.value(TICKS - 1, id).copied());
            (last.collect::<Vec<_>>(), session.spent().logical)
        });
        assert_eq!(done[0], done[1], "{seed}");
    }
}
/// **What a call may spend on its own work decides the same with a limit and without one,**
/// however much more has to be restored. A refused call leaves everything as it was.
#[test]
fn a_budget_for_logical_work_allows_the_same() {
    const TICKS: u64 = 30;
    for seed in 1..=GRAPHS {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
        let (store, first) = random_graph(&mut r);
        let graph = Graph::open(&store, first).unwrap();
        let seed = r.draw();
        let done = |held_ticks: u64, operations: u64| {
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            let mut session = observed(&graph, seed, TICKS, options);
            session.change_options(|options| options.evaluation = Evaluation::OnDemand);
            session.intervene(&graph, 1, 3, Some(77)).unwrap();
            session.change_options(|options| options.budget.logical.operations = operations);
            let status = |session: &Session<Chooses>| {
                let last = (1..=NODES).map(|id| format!("{:?}", session.status(TICKS - 1, id)));
                last.collect::<Vec<_>>()
            };
            let before = status(&session);
            let done = session.demand(&graph, TICKS - 1, 1..=NODES).map(drop);
            if done.is_err() {
                assert_eq!(before, status(&session), "{seed}");
            }
            (done, status(&session), session.spent().logical)
        };
        let needs = done(u64::MAX, u64::MAX).2.operations;
        for allowed in [needs, needs.saturating_sub(1)] {
            let both = [u64::MAX, LONGEST + 2].map(|held| done(held, allowed));
            assert_eq!(both[0].0, both[1].0, "{seed}");
            assert_eq!(both[0].1, both[1].1, "{seed}");
            assert_eq!(both[0].0.is_ok(), allowed == needs, "{seed}");
        }
    }
}

/// Two results that a third one could choose. Only the first is ever chosen.
struct Picks;
const PICKED: Id = 1;
const OTHER: Id = 2;
const PICKS: Id = 3;
const BACK: u64 = 3;
/// What the other one does if it runs.
static MODE: AtomicU8 = AtomicU8::new(WELL);
const WELL: u8 = 0;
const REFUSES: u8 = 1;
const PANICS: u8 = 2;
const IS_DEAR: u8 = 3;
impl Operations for Picks {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        edge.port.into()
    }
    fn is_candidate(&self, _: &Outgoing<'_>) -> bool {
        true
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let picked = call.inputs.iter().filter(|i| i.edge.target == PICKED);
        Ok(picked.map(|input| input.edge.id).collect())
    }
    fn cost(&self, call: &Call<'_, u64>) -> u64 {
        match call.node.id == OTHER && MODE.load(SeqCst) == IS_DEAR {
            true => 1_000_000,
            false => 1,
        }
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        if call.node.id == OTHER {
            match MODE.load(SeqCst) {
                REFUSES => return Err(()),
                PANICS => panic!("the other one"),
                _ => {}
            }
        }
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
    }
}
/// **Nothing fails because of a result that nobody needs.** One that could be chosen is
/// taken in beforehand, and if that is not possible, the call goes on without it.
#[test]
fn a_result_that_is_only_possible_makes_no_call_fail() {
    const TICKS: u64 = 40;
    const HELD: u64 = 6;
    let mut edits: Vec<_> = [PICKED, OTHER, PICKS]
        .map(|id| Edit::PutNode(id, body("Sum")))
        .into();
    let read = |id, target| EdgeDecl {
        id,
        target,
        port: BACK as _,
        weight: 1.0,
        body: body("READS"),
    };
    edits.push(Edit::SetRow(PICKS, vec![read(11, PICKED), read(12, OTHER)]));
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    for (mode, is_settled) in (WELL..=IS_DEAR).flat_map(|mode| [(mode, false), (mode, true)]) {
        MODE.store(WELL, SeqCst);
        let mut both = [u64::MAX, 0].map(|held_ticks| {
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            let mut session = Session::new(Picks, &graph, options).unwrap();
            for tick in 0..TICKS {
                let seen = [(PICKED, tick), (OTHER, 2 * tick), (PICKS, 0)];
                session.observe(&graph, seen).unwrap();
            }
            session
        });
        MODE.store(mode, SeqCst);
        let tick = if is_settled { TICKS - HELD } else { 20 };
        let done = both.each_mut().map(|session| {
            session.change_options(|options| {
                options.held_ticks = options.held_ticks.max(HELD);
                options.budget.physical.cost = 1000;
            });
            let run = || match is_settled {
                true => session.settle(&graph).map(drop),
                false => session.demand(&graph, tick, [PICKS]).map(drop),
            };
            let done = catch_unwind(AssertUnwindSafe(run)).map_err(drop);
            let value = session.value(tick, PICKS).copied();
            (done, value, session.spent().logical)
        });
        if !is_settled || mode == WELL {
            assert!(matches!(done[0].0, Ok(Ok(()))) && done[0].1.is_some());
        }
        let is_needed = is_settled && mode != WELL;
        match is_needed {
            // The other one is wanted itself here, at the ticks that are held.
            true => assert!(!matches!(done[1].0, Ok(Ok(()))), "{mode}"),
            false => assert_eq!(done[0], done[1], "{mode} {is_settled}"),
        }
    }
    MODE.store(WELL, SeqCst);
}
