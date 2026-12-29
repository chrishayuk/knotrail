#![cfg(feature = "compute")]
//! With a limit on held ticks a call takes in results that nobody has asked for, to restore
//! others or in case an operation chooses them. None of that makes something run for the first
//! time, and whoever asks for it later in the same call pays for it.
#[path = "random/congruential.rs"]
mod random;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use random::Random;
use std::{collections::BTreeSet, mem::take, sync::Mutex};

const NODES: Id = 12;
/// It is told the tick, adds its own number, and everybody reads it.
const CLOCK: Id = 50;
const TICKS: u64 = 30;

/// Chooses by value which of its candidates it reads, and notes where it ran.
#[derive(Default)]
struct Chooses(Mutex<BTreeSet<(u64, Id)>>);
impl Operations for Chooses {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        edge.port.into()
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.id % 2 == 1
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let sum = mixed(call, 3);
        let offers = call.inputs.iter().map(|input| input.edge);
        let chosen =
            offers.filter(|edge| self.is_candidate(edge) && (sum >> (edge.id % 13)) & 1 == 1);
        Ok(chosen.map(|edge| edge.id).collect())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let clock = call.inputs.iter().find(|input| input.edge.target == CLOCK);
        if let Some(tick) = clock.and_then(|clock| clock.value()) {
            self.0.lock().unwrap().insert((*tick - CLOCK, call.node.id));
        }
        Ok(mixed(&call, 0).wrapping_add(call.node.id))
    }
}
/// What was observed, or else this, and all that can be read.
fn mixed(call: &Call<'_, u64>, or: u64) -> u64 {
    let read = call.inputs.iter().filter_map(|input| input.value());
    read.fold(call.observed.copied().unwrap_or(or), |sum, value| {
        sum.wrapping_mul(31).wrapping_add(*value)
    })
}
fn below(random: &mut Random, n: u64) -> u64 {
    random.draw() % n
}
fn edits(random: &mut Random) -> Vec<Edit> {
    let body = || Body::new("Chooses", 1, &[]).unwrap();
    let read = |id, target, port| EdgeDecl {
        id,
        target,
        port,
        weight: 1.0,
        body: body(),
    };
    let nodes = (1..=NODES).chain([CLOCK]);
    let mut edits: Vec<Edit> = nodes.map(|id| Edit::PutNode(id, body())).collect();
    for id in 1..=NODES {
        let mut row = vec![read(100 * id + 98, CLOCK, 0)];
        for slot in 0..1 + below(random, 4) {
            let delay = below(random, 8) as u32;
            // Without a delay only what has a smaller number.
            let targets = if delay == 0 { id - 1 } else { NODES };
            if targets > 0 {
                row.push(read(100 * id + slot, 1 + below(random, targets), delay));
            }
        }
        edits.push(Edit::SetRow(id, row));
    }
    edits
}
/// Ask for few places, change much of what they rest on, and ask for the last tick. Returns
/// where something ran, all that was asked for in the end, and the logical work of that.
fn story(
    graph: &Graph<'_>,
    seed: u64,
    held_ticks: u64,
) -> (BTreeSet<(u64, Id)>, Vec<Option<u64>>, Work) {
    let options = Options {
        held_ticks,
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let mut session = Session::new(Chooses::default(), graph, options).unwrap();
    let mut random = Random(seed);
    let asks = 1 + below(&mut random, 6);
    for tick in 0..TICKS {
        let given = (1..=NODES).map(|id| (id, below(&mut random, 1000)));
        let given: Vec<_> = given.chain([(CLOCK, tick)]).collect();
        session.observe(graph, given).unwrap();
        if below(&mut random, asks) == 0 {
            let id = 1 + below(&mut random, NODES);
            session.demand(graph, tick, [id]).unwrap();
        }
    }
    for _ in 0..2 {
        for id in 1..=NODES {
            let (kind, tick) = (below(&mut random, 4), 1 + below(&mut random, 9));
            let value = below(&mut random, 1000);
            match kind {
                0 => _ = session.withdraw(graph, tick, id).unwrap(),
                1 => _ = session.intervene(graph, tick, id, Some(value)).unwrap(),
                _ => {}
            }
        }
        let id = 1 + below(&mut random, NODES);
        session.demand(graph, TICKS - 1, [id]).unwrap();
    }
    session.demand(graph, TICKS - 1, 1..=NODES).unwrap();
    let values = (1..=NODES).map(|id| session.value(TICKS - 1, id).copied());
    let values = values.collect();
    let ran = take(&mut *session.operations().0.lock().unwrap());
    (ran, values, session.spent().logical)
}
#[test]
fn what_never_ran_does_not_run_on_the_way_to_what_did() {
    for seed in 0..120 {
        let mut store = Store::new();
        let first = commit(&store, &[], &edits(&mut Random(seed))).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let [free, less] = [u64::MAX, 9].map(|held_ticks| story(&graph, seed, held_ticks));
        assert_eq!((&less.1, less.2), (&free.1, free.2), "{seed}");
        let early: Vec<_> = less.0.difference(&free.0).collect();
        assert!(early.is_empty(), "{seed}: {early:?}");
    }
}

/// Supply values where nothing has run and ask for them, take them all back, and ask for the
/// last tick. Returns where something ran.
fn supplied(graph: &Graph<'_>, seed: u64, held_ticks: u64) -> BTreeSet<(u64, Id)> {
    let options = Options {
        held_ticks,
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let mut session = Session::new(Chooses::default(), graph, options).unwrap();
    let mut random = Random(seed);
    let mut places = vec![];
    for tick in 0..TICKS {
        let given = (1..=NODES).map(|id| (id, below(&mut random, 1000)));
        let given: Vec<_> = given.chain([(CLOCK, tick)]).collect();
        session.observe(graph, given).unwrap();
        for id in 1..=NODES {
            let value = below(&mut random, 1000);
            if !value.is_multiple_of(3) {
                continue;
            }
            session.intervene(graph, tick, id, Some(value)).unwrap();
            session.demand(graph, tick, [id]).unwrap();
            places.push((tick, id));
        }
    }
    for (tick, id) in places {
        session.intervene(graph, tick, id, None).unwrap();
    }
    session.demand(graph, TICKS - 1, 1..=NODES).unwrap();
    let mut ran = session.operations().0.lock().unwrap();
    take(&mut *ran)
}
#[test]
fn what_was_only_supplied_has_not_run() {
    let mut fewer = 0;
    for seed in 0..120 {
        let mut store = Store::new();
        let first = commit(&store, &[], &edits(&mut Random(seed))).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let [free, less] = [u64::MAX, 9].map(|held_ticks| supplied(&graph, seed, held_ticks));
        let early: Vec<_> = less.difference(&free).collect();
        assert!(early.is_empty(), "{seed}: {early:?}");
        fewer += usize::from(free.len() < (TICKS * NODES) as usize);
    }
    // Otherwise there would be nothing that could run early.
    assert!(fewer > 50, "{fewer}");
}

/// Release results, hold more ticks or fewer, and settle all in a probe. That restores what a
/// limit let go of first, and it can need what was released. The probe asks for that
/// afterwards, and it is in the window already.
fn charges(graph: &Graph<'_>, seed: u64, limit: Option<u64>) -> Vec<Work> {
    let options = Options {
        held_ticks: limit.unwrap_or(u64::MAX),
        evaluation: [Evaluation::Eager, Evaluation::OnDemand][seed as usize % 2],
        ..Options::DEFAULT
    };
    let mut session = Session::new(Chooses::default(), graph, options).unwrap();
    let mut random = Random(seed);
    let mut charged = vec![];
    for tick in 0..TICKS {
        let given = (1..=NODES).map(|id| (id, below(&mut random, 1000)));
        let given: Vec<_> = given.chain([(CLOCK, tick)]).collect();
        session.observe(graph, given).unwrap();
        charged.push(session.spent().logical);
        let (kind, held_ticks) = (below(&mut random, 6), below(&mut random, 14));
        let earlier = below(&mut random, tick + 1);
        match kind {
            0 if limit.is_some() => session.change_options(|o| o.held_ticks = held_ticks),
            1 => session.release(graph, earlier).unwrap(),
            2 | 3 => _ = session.probe(|probe| probe.settle(graph).unwrap()),
            4 => {
                let id = 1 + below(&mut random, NODES);
                session.demand(graph, earlier, [id]).unwrap();
            }
            _ => {}
        }
        charged.push(session.spent().logical);
    }
    charged
}
#[test]
fn what_only_a_lost_result_needed_is_charged_to_whoever_asks_for_it() {
    for seed in 0..120 {
        let mut store = Store::new();
        let first = commit(&store, &[], &edits(&mut Random(seed))).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let [free, less] = [None, Some(seed % 7)].map(|limit| charges(&graph, seed, limit));
        assert_eq!(less, free, "{seed}");
    }
}
