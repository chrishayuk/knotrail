#![cfg(feature = "compute")]
//! A change that stops where values stay as they were ends at the same place with a limit on
//! held ticks and without one. It is charged the same, and refused at the same limit.
#[path = "random/congruential.rs"]
mod random;
#[path = "early_stop/small.rs"]
mod small;

use knotrail::{
    compute::{Evaluation, Options, Refusal, Session, Status, Trace, Work},
    ordered2::{Graph, Store},
    Id, Pin,
};
use random::Random;
use small::*;
use std::cell::RefCell;

/// What a caller is told.
type Told = (Result<(), Refusal<Id>>, Work);

/// How far a refused call came depends on the order in which it goes.
fn told(session: &Session<Small>, done: Result<Trace, Refusal<Id>>) -> Told {
    match done {
        Ok(_) => (Ok(()), session.spent().logical),
        Err(refusal) => (Err(refusal), Work::default()),
    }
}
/// Whatever is held is the same. All else is the same once it is asked for, and costs nothing.
fn alike(free: &mut Session<Small>, less: &mut Session<Small>, graph: &Graph<'_>, asks: bool) {
    assert_eq!(free.ticks(), less.ticks());
    for tick in 0..free.ticks() {
        for id in (1..=NODES).filter(|id| graph.get(*id).is_ok()) {
            let is_lost = less.status(tick, id) == Some(Status::Lost);
            if is_lost && asks && free.value(tick, id).is_some() {
                less.demand(graph, tick, [id]).unwrap();
                assert_eq!(less.spent().logical, Work::default(), "{tick} {id}");
            } else if is_lost {
                continue;
            }
            assert_eq!(free.status(tick, id), less.status(tick, id), "{tick} {id}");
            assert_eq!(free.cause(tick, id), less.cause(tick, id), "{tick} {id}");
            assert_eq!(free.provenance(tick, id), less.provenance(tick, id));
        }
    }
}
/// Give both the same call with room for ever more places, until it is not refused for that.
/// So it is asked with exactly what it needs and with one less.
fn climb(
    sessions: &mut [Session<Small>; 2],
    (is_climbing, is_settled): (bool, bool),
    act: impl Fn(&mut Session<Small>) -> Result<Trace, Refusal<Id>>,
) -> (Told, u64) {
    let rungs = (0..200).filter(|_| is_climbing).chain([LIMITS.operations]);
    for (refused, operations) in (0..).zip(rungs) {
        let [free, less] = sessions.each_mut().map(|session| {
            session.change_options(|o| o.operations = operations);
            let done = act(session);
            session.change_options(|o| o.operations = LIMITS.operations);
            told(session, done)
        });
        let is_limit = |told: &Told| matches!(told.0, Err(Refusal::Limit));
        // While something is in doubt, one that there are several reasons to refuse can be
        // told another one of them.
        if is_settled || free.0.is_ok() || less.0.is_ok() {
            assert_eq!(format!("{free:?}"), format!("{less:?}"), "{operations}");
        }
        if !is_limit(&free) && !is_limit(&less) {
            return (free, refused);
        }
    }
    panic!("no limit was enough");
}
/// What can be read in a probe: the value and the cause of whatever is not lost.
type Seen = Vec<Option<(Option<u64>, Option<Pin>)>>;

fn seen(session: &Session<Small>) -> Seen {
    let places = (0..session.ticks()).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let read = places.map(|(tick, id)| {
        let is_lost = session.status(tick, id) == Some(Status::Lost);
        let value = session.value(tick, id).copied();
        (!is_lost).then(|| (value, session.cause(tick, id)))
    });
    read.collect()
}
/// How often something happened in a history.
#[derive(Default)]
struct Count {
    stopped: u64,
    refused: u64,
    revised: u64,
    restored: u64,
    removed: u64,
}
#[test]
fn a_limit_changes_neither_where_a_change_stops_nor_its_charge() {
    let mut all = Count::default();
    for seed in 0..600 {
        let count = in_time(format!("history {seed}"), move || history(seed));
        all.stopped += count.stopped;
        all.refused += count.refused;
        all.revised += count.revised;
        all.restored += count.restored;
        all.removed += count.removed;
    }
    let Count {
        stopped,
        refused,
        revised,
        restored,
        removed,
    } = all;
    println!(
        "stopped {stopped} refused {refused} revised {revised} restored {restored} \
         removed {removed}"
    );
    assert!(stopped > 500 && refused > 5_000 && revised > 2_000);
    assert!(restored > 2_000 && removed > 1_000);
}
fn history(seed: u64) -> Count {
    let mut count = Count::default();
    let mut random = Random(seed);
    let chances = Chances {
        history: [6, 60][seed as usize % 2],
        backward: [4, 40, 40][seed as usize % 3],
    };
    let mut ranks: Vec<u64> = (0..=NODES).collect();
    let mut store = Store::new();
    let mut tip = first(&mut random, &mut store, &ranks, &chances);
    let mut sessions = [u64::MAX, seed % 6].map(|held_ticks| {
        let options = Options {
            held_ticks,
            remembered: [0, LIMITS.remembered][seed as usize % 7 % 2],
            ..LIMITS
        };
        Session::new(Small, &Graph::open(&store, tip).unwrap(), options).unwrap()
    });
    let mut is_later = false;
    for _ in 0..40 {
        let ticks = sessions[0].ticks();
        let kind = match ticks {
            0..=5 => 0,
            _ => random.below(14),
        };
        let place = (random.below(ticks.max(1)), 1 + random.below(NODES));
        let mut next = tip;
        if (2..=5).contains(&kind) || kind == 10 {
            let old = ranks.clone();
            let edit = 2 + (kind + place.0) % 4;
            let edits = edits(&mut random, (&store, tip), &mut ranks, &chances, edit);
            if kind == 10 {
                ranks = old;
            }
            next = build(&mut store, &[tip], &edits);
        }
        if kind > 10 {
            let graph = Graph::open(&store, tip).unwrap();
            // Whoever was given something cannot go, and that is refused.
            let id = 1 + random.below(NODES);
            if graph.get(id).is_err() {
                continue;
            }
            let edits = without(&graph, id);
            next = build(&mut store, &[tip], &edits);
        }
        let [graph_now, graph] = [tip, next].map(|pin| Graph::open(&store, pin).unwrap());
        if graph_now.get(place.1).is_err() || kind != 13 && graph.get(place.1).is_err() {
            continue;
        }
        for session in sessions.iter_mut().filter(|s| s.traces_provenance()) {
            session
                .skip_provenance(&Graph::open(&store, tip).unwrap())
                .unwrap();
        }
        let values: Vec<(Id, u64)> = (0..random.below(3))
            .map(|_| (1 + random.below(GIVENS), random.below(3)))
            .collect();
        let replaced = (random.below(2) > 0).then(|| random.below(3));
        // Now and then something is left in doubt, and then neither can stop.
        is_later = !is_later && random.below(10) == 0;
        let evaluation = match is_later {
            true => Evaluation::OnDemand,
            false => Evaluation::Eager,
        };
        for session in &mut sessions {
            session.change_options(|o| o.evaluation = evaluation);
        }
        let shown = RefCell::new(vec![]);
        let act = |session: &mut Session<Small>| match kind {
            0 | 1 => session.observe(&graph, values.clone()),
            2..=5 => session.revise(&graph),
            6 => session.intervene(&graph, place.0, place.1, replaced),
            7 => session.withdraw(&graph, place.0, 1 + place.1 % GIVENS),
            8 => session.reinstate(&graph, place.0, 1 + place.1 % GIVENS),
            9 => session.probe(|probe| probe.intervene(&graph, place.0, place.1, replaced)),
            10 => session.probe(|probe| {
                probe.intervene(&graph_now, place.0, place.1, replaced)?;
                probe.revise(&graph)
            }),
            11 => session.revise(&graph),
            _ => session.probe(|probe| {
                let revised = probe.revise(&graph);
                shown.borrow_mut().push(seen(probe));
                if kind == 12 {
                    return revised;
                }
                // If that was refused, the probe goes on as if it had not been asked.
                let on = match revised {
                    Ok(_) => &graph,
                    Err(_) => &graph_now,
                };
                let done = probe.intervene(on, place.0, place.1, replaced);
                shown.borrow_mut().push(seen(probe));
                revised.and(done)
            }),
        };
        let is_climbing = random.below(3) == 0;
        let is_there = |place: (u64, Id)| {
            graph_now.get(place.1).is_err() || sessions[0].status(place.0, place.1).is_some()
        };
        let mut places = (0..ticks).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
        let is_settled = places.all(is_there) && !is_later;
        let (called, rungs) = climb(&mut sessions, (is_climbing, is_settled), act);
        count.refused += rungs;
        if called.0.is_ok() {
            // The last calls of both.
            let shown = shown.into_inner();
            let each = if kind == 13 { 2 } else { 1 };
            let last = shown.len().saturating_sub(2 * each);
            let (free, less) = shown[last..].split_at(shown[last..].len() / 2);
            for (free, less) in free.iter().flatten().zip(less.iter().flatten()) {
                assert!(less.is_none() || free == less, "{free:?} {less:?}");
            }
            count.removed += u64::from(kind > 10);
        }
        if called.0.is_ok() && (kind < 9 || kind == 11) {
            tip = next;
            let behind = (ticks - place.0.min(ticks)) * NODES;
            count.stopped += u64::from((6..9).contains(&kind) && called.1.operations < behind / 4);
            count.revised += u64::from((2..=5).contains(&kind) || kind == 11);
        }
        count.restored += u64::from(sessions[1].spent().restoring.operations > 0);
        let graph = Graph::open(&store, tip).unwrap();
        let asks = random.below(8) == 0;
        let [free, less] = &mut sessions;
        alike(free, less, &graph, asks);
    }
    count
}
/// An occurrence that others read, now or some ticks later, is taken out of the graph.
mod removing {
    use super::small::in_time;
    use knotrail::{compute::*, ordered2::*, pin, Id, Pin};

    const TICKS: u64 = 10;
    const LAST: Id = 3;

    /// Adds up what it reads and what was observed.
    struct Sums;
    impl Operations for Sums {
        type Value = u64;
        type Error = Id;
        fn version(&self) -> Pin {
            [1; 32]
        }
        fn identity(&self, value: &u64) -> Pin {
            pin(&value.to_le_bytes())
        }
        fn delay(&self, edge: &Outgoing<'_>) -> u64 {
            u64::from(edge.port)
        }
        fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
            Dependence::Value
        }
        fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
            let read = call.inputs.iter().filter_map(|input| input.value());
            Ok(read.sum::<u64>() + call.observed.copied().unwrap_or(0))
        }
    }
    /// What is said of the last occurrence at each tick, once it is asked for.
    fn last(probe: &mut Probe<'_, Sums>, graph: &Graph<'_>) -> Vec<Option<u64>> {
        let read = |tick| {
            probe.demand(graph, tick, [LAST]).unwrap();
            probe.value(tick, LAST).copied()
        };
        (0..TICKS).map(read).collect()
    }
    fn every(session: &Session<Sums>) -> Vec<String> {
        let places = (0..TICKS).flat_map(|tick| (1..=LAST).map(move |id| (tick, id)));
        places
            .map(|(tick, id)| {
                let (status, cause) = (session.status(tick, id), session.cause(tick, id));
                format!("{tick} {id} {status:?} {cause:?}")
            })
            .collect()
    }
    fn removes_what_was_read(delay: u32, held_ticks: u64) {
        let body = || Body::new("Sum", 1, &[]).unwrap();
        let read = |id, target, port| EdgeDecl {
            id,
            target,
            port,
            weight: 1.0,
            body: body(),
        };
        let mut store = Store::new();
        let mut edits: Vec<_> = (1..=LAST).map(|id| Edit::PutNode(id, body())).collect();
        edits.push(Edit::SetRow(2, vec![read(10, 1, 0)]));
        edits.push(Edit::SetRow(3, vec![read(11, 1, 0), read(12, 2, delay)]));
        let whole = commit(&store, &[], &edits).unwrap();
        let whole = whole.admit(&mut store).unwrap();
        let edits = [
            Edit::RemoveEdge(12),
            Edit::SetRow(2, vec![]),
            Edit::RemoveNode(2),
        ];
        let less = commit(&store, &[whole], &edits).unwrap();
        let less = less.admit(&mut store).unwrap();
        let [whole, less] = [whole, less].map(|pin| Graph::open(&store, pin).unwrap());
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        let mut session = Session::new(Sums, &whole, options).unwrap();
        assert!(session.skip_provenance(&whole).unwrap());
        for tick in 0..TICKS {
            session.observe(&whole, [(1, tick)]).unwrap();
        }
        let before = every(&session);
        // The first occurrence passes its tick on, and the second one did so with a delay.
        let alone: Vec<_> = (0..TICKS).map(Some).collect();
        let read = |tick: u64| tick + tick.checked_sub(delay.into()).unwrap_or(0);
        let both: Vec<_> = (0..TICKS).map(|tick| Some(read(tick))).collect();

        session.probe(|probe| {
            probe.revise(&less).unwrap();
            assert_eq!(last(probe, &less), alone);
            assert_eq!(probe.status(TICKS - 1, 2), None);
            // And back again, still in the same probe.
            probe.revise(&whole).unwrap();
            assert_eq!(last(probe, &whole), both);
        });
        assert_eq!(every(&session), before);
        // One that is refused leaves the probe as it was.
        for operations in [0, 1, 3] {
            session.change_options(|options| options.operations = operations);
            session.probe(|probe| {
                assert!(matches!(probe.revise(&less), Err(Refusal::Limit)));
                assert_eq!(every(probe), before);
            });
            assert_eq!(every(&session), before);
        }
        session.change_options(|options| options.operations = Options::DEFAULT.operations);
        // Something that was given does not count any more, and then it goes.
        session.probe(|probe| {
            probe.withdraw(&whole, 1, 1).unwrap();
            probe.revise(&less).unwrap();
            let mut expected = alone.clone();
            expected[1] = Some(0);
            assert_eq!(last(probe, &less), expected);
        });
        assert_eq!(every(&session), before);
        session.revise(&less).unwrap();
        for tick in 0..TICKS {
            session.demand(&less, tick, [LAST]).unwrap();
            assert_eq!(session.value(tick, LAST), Some(&tick));
        }
    }
    #[test]
    fn a_probe_can_remove_what_was_read() {
        for delay in 0..3 {
            for held_ticks in [u64::MAX, 4, 1, 0] {
                let name = format!("delay {delay}, {held_ticks} ticks held");
                in_time(name, move || removes_what_was_read(delay, held_ticks));
            }
        }
    }
}
/// Where what most operations have no effect on is easy to see.
mod coarse {
    use knotrail::{compute::*, ordered2::*, pin, Id, Pin};

    const NODES: Id = 6;
    const TICKS: u64 = 40;

    /// The second occurrence says only whether what it reads is large. All others pass on
    /// what they read. The first one after it also reads itself at the tick before.
    struct Coarse;
    impl Operations for Coarse {
        type Value = u64;
        type Error = Id;
        fn version(&self) -> Pin {
            [1; 32]
        }
        fn identity(&self, value: &u64) -> Pin {
            pin(&value.to_le_bytes())
        }
        fn delay(&self, edge: &Outgoing<'_>) -> u64 {
            u64::from(edge.port)
        }
        fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
            Dependence::Value
        }
        fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
            let read = call.inputs.iter().filter_map(|input| input.value());
            let sum = read.sum::<u64>() + call.observed.copied().unwrap_or(0);
            Ok(match call.node.id {
                2 => u64::from(sum > 100),
                _ => sum,
            })
        }
    }
    fn graph() -> (Store<'static>, Pin) {
        let body = || Body::new("Coarse", 1, &[]).unwrap();
        let mut edits: Vec<_> = (1..=NODES).map(|id| Edit::PutNode(id, body())).collect();
        edits.extend((2..=NODES).map(|id| {
            let read = |slot, target, port| EdgeDecl {
                id: 100 * id + slot,
                target,
                port,
                weight: 1.0,
                body: body(),
            };
            let mut row = vec![read(0, id - 1, 0)];
            if id == 3 {
                row.push(read(1, 3, 1));
            }
            Edit::SetRow(id, row)
        }));
        let mut store = Store::new();
        let first = commit(&store, &[], &edits).unwrap();
        let first = first.admit(&mut store).unwrap();
        (store, first)
    }
    /// The call may examine few places, and it needs only two. Whoever holds few ticks must
    /// not be refused.
    #[test]
    fn a_limit_does_not_refuse_a_change_that_stops_early() {
        let (store, first) = graph();
        let graph = Graph::open(&store, first).unwrap();
        let ends = [u64::MAX, 20, 3].map(|held_ticks| {
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            let mut session = Session::new(Coarse, &graph, options).unwrap();
            assert!(session.skip_provenance(&graph).unwrap());
            for tick in 0..TICKS {
                session.observe(&graph, [(1, tick)]).unwrap();
            }
            session.change_options(|options| options.operations = 4);
            [TICKS - 1, TICKS - 10, 2].map(|tick| {
                let done = session.intervene(&graph, tick, 1, Some(50)).map(|_| ());
                (done, session.spent().logical)
            })
        });
        for less in &ends[1..] {
            assert_eq!(less, &ends[0]);
        }
    }
}
/// Where a result depends on what is found, and not only on what is read.
mod finding {
    use knotrail::{compute::*, ordered2::*, pin, Id, Pin};

    const TICKS: u64 = 40;
    const MARKED: &str = "Marked";
    /// The first one that has this mark.
    const FIRST: Id = 10;

    fn topic() -> Topic {
        Topic::new("marked", &[])
    }
    /// The first occurrence counts those with a mark. The others pass on what they read.
    struct Counting;
    impl Operations for Counting {
        type Value = u64;
        type Error = Id;
        fn version(&self) -> Pin {
            [1; 32]
        }
        fn identity(&self, value: &u64) -> Pin {
            pin(&value.to_le_bytes())
        }
        fn delay(&self, edge: &Outgoing<'_>) -> u64 {
            u64::from(edge.port)
        }
        fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
            Dependence::Value
        }
        fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
            let is_marked = node.record.label == MARKED;
            is_marked.then(topic).into_iter().collect()
        }
        fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
            (node.id == 1).then(topic).into_iter().collect()
        }
        fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
            let read = call.inputs.iter().filter_map(|input| input.value());
            let found = call.found(&topic()).map_or(0, |found| found.len() as u64);
            Ok(read.sum::<u64>() + found)
        }
    }
    fn put(id: Id, label: &str) -> Edit {
        Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
    }
    /// What was found before the graph changed is asked of what there was then. Otherwise a
    /// result that was let go of would look as if it had not changed.
    #[test]
    fn a_limit_does_not_stop_a_change_of_what_is_found() {
        let read = |owner: Id, port| EdgeDecl {
            id: 100 * owner,
            target: owner - 1,
            port,
            weight: 1.0,
            body: Body::new("reads", 1, &[]).unwrap(),
        };
        let mut store = Store::new();
        let mut edits: Vec<_> = (1..=3).map(|id| put(id, "Counting")).collect();
        edits.push(put(FIRST, MARKED));
        // One reads it at the same tick, and one of an earlier tick.
        edits.push(Edit::SetRow(2, vec![read(2, 1)]));
        edits.push(Edit::SetRow(3, vec![read(3, 0)]));
        let first = commit(&store, &[], &edits).unwrap();
        let first = first.admit(&mut store).unwrap();
        let mut commits = vec![];
        for next in [
            vec![put(FIRST + 1, MARKED)],
            // One comes and one goes, so nothing behind it changes.
            vec![put(FIRST + 2, MARKED), Edit::RemoveNode(FIRST)],
            vec![Edit::RemoveNode(FIRST + 1), Edit::RemoveNode(FIRST + 2)],
        ] {
            let parent = commits.last().copied().unwrap_or(first);
            let next = commit(&store, &[parent], &next).unwrap();
            commits.push(next.admit(&mut store).unwrap());
        }
        let ends = [u64::MAX, 20, 3, 1, 0].map(|held_ticks| {
            let first = Graph::open(&store, first).unwrap();
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            let mut session = Session::new(Counting, &first, options).unwrap();
            assert!(session.skip_provenance(&first).unwrap());
            for _ in 0..TICKS {
                session.observe(&first, []).unwrap();
            }
            let mut told = vec![];
            for commit in &commits {
                let graph = Graph::open(&store, *commit).unwrap();
                session.revise(&graph).unwrap();
                assert!(!session.traces_provenance());
                told.push((session.spent().logical, vec![]));
                for tick in 0..TICKS {
                    session.demand(&graph, tick, 1..=3).unwrap();
                    assert_eq!(session.spent().logical, Work::default());
                    let values = (1..=3).map(|id| session.value(tick, id).copied());
                    told.last_mut().unwrap().1.extend(values);
                }
            }
            told
        });
        for less in &ends[1..] {
            assert_eq!(less, &ends[0]);
        }
    }
}
