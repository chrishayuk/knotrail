#![cfg(all(feature = "compute", feature = "sqlite"))]
//! After an opening a change that stops where values stay as they were ends at the same place
//! with a limit on held ticks and without one, however few results were saved.
#[path = "random/congruential.rs"]
mod random;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "early_stop/small.rs"]
mod small;

use knotrail::{
    compute::{Codec, Options, Refusal, Session, Sessions, Status, Trace, Work},
    ordered2::{commit, Durability, Graph, Repository, Store, Verify},
    Id, Pin,
};
use random::Random;
use scratch::Scratch;
use small::*;
use std::sync::Arc;

struct Plain;
impl Codec for Plain {
    type Value = u64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
type Told = (Result<(), Refusal<Id>>, Work);

fn told(session: &Session<Small>, done: Result<Trace, Refusal<Id>>) -> Told {
    match done {
        Ok(_) => (Ok(()), session.spent().logical),
        Err(refusal) => (Err(refusal), Work::default()),
    }
}
fn alike(free: &mut Session<Small>, less: &mut Session<Small>, graph: &Graph<'_>, asks: bool) {
    for tick in 0..free.ticks() {
        for id in 1..=NODES {
            for session in [&mut *free, &mut *less] {
                if asks && session.status(tick, id) == Some(Status::Lost) {
                    session.demand(graph, tick, [id]).unwrap();
                    assert_eq!(session.spent().logical, Work::default(), "{tick} {id}");
                }
            }
            let is_lost = |s: &Session<Small>| s.status(tick, id) == Some(Status::Lost);
            if !is_lost(free) && !is_lost(less) {
                assert_eq!(free.status(tick, id), less.status(tick, id), "{tick} {id}");
                assert_eq!(free.cause(tick, id), less.cause(tick, id), "{tick} {id}");
            }
        }
    }
}
#[test]
fn a_limit_changes_nothing_after_an_opening_either() {
    let (mut refused, mut stopped, mut restored) = (0, 0, 0);
    for seed in 0..24 {
        let count = in_time(format!("history {seed}"), move || history(seed));
        refused += count.0;
        stopped += count.1;
        restored += count.2;
    }
    println!("stopped {stopped} refused {refused} restored {restored}");
    assert!(stopped > 100 && refused > 1_000 && restored > 100);
}
/// How often a call was refused, stopped early and restored something.
fn history(seed: u64) -> (u64, u64, u64) {
    let (mut refused, mut stopped, mut restored) = (0, 0, 0);
    let mut random = Random(seed);
    let chances = Chances {
        history: [6, 60][seed as usize % 2],
        backward: 40,
    };
    let ranks: Vec<u64> = (0..=NODES).collect();
    let dir = Scratch::new();
    let mut repo = Repository::create(&dir.0.join("graph"), Durability::System).unwrap();
    let edits = first_edits(&mut random, &ranks, &chances);
    let first = commit(&Store::new(), &[], &edits).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let graph = Graph::open(&store, first.pin()).unwrap();
    // Room for all results that are saved, or for few of them or none.
    let limits = [
        (u64::MAX, 1 << 24),
        (seed % 6, [1 << 24, 2_000, 0][seed as usize % 3]),
    ];
    let options = limits.map(|(held_ticks, _)| Options {
        held_ticks,
        ..LIMITS
    });
    let mut sessions = options
        .each_ref()
        .map(|options| Session::new(Small, &graph, options.clone()).unwrap());
    for turn in 0..40 {
        let ticks = sessions[0].ticks();
        if turn % 10 == 9 {
            for (at, (_, room)) in limits.into_iter().enumerate() {
                let saved = Arc::new(Sessions::of(&mut repo, Plain, room).unwrap());
                let name = format!("session {at}");
                saved.save(&mut repo, &name, &mut sessions[at]).unwrap();
                let opened = saved.open(&repo, &name, Small, &store, options[at].clone());
                sessions[at] = opened.unwrap().unwrap();
            }
        }
        if ticks > 0 {
            for session in &mut sessions {
                session.skip_provenance(&graph).unwrap();
            }
        }
        let kind = match ticks {
            0..=5 => 0,
            _ => random.below(6),
        };
        let place = (random.below(ticks.max(1)), 1 + random.below(NODES));
        let given = 1 + place.1 % GIVENS;
        let values: Vec<(Id, u64)> = (0..random.below(3))
            .map(|_| (1 + random.below(GIVENS), random.below(3)))
            .collect();
        let replaced = (random.below(2) > 0).then(|| random.below(3));
        let act = |session: &mut Session<Small>| match kind {
            0 | 1 => session.observe(&graph, values.clone()),
            2 | 3 => session.intervene(&graph, place.0, place.1, replaced),
            4 => session.withdraw(&graph, place.0, given),
            _ => session.reinstate(&graph, place.0, given),
        };
        for operations in 0.. {
            let [free, less] = sessions.each_mut().map(|session| {
                session.change_options(|o| o.operations = operations);
                let done = act(session);
                session.change_options(|o| o.operations = LIMITS.operations);
                told(session, done)
            });
            assert_eq!(
                format!("{free:?}"),
                format!("{less:?}"),
                "{seed} {turn} {operations}"
            );
            if !matches!(free.0, Err(Refusal::Limit)) {
                let behind = (ticks - place.0) * NODES;
                let is_short = free.0.is_ok() && free.1.operations < behind / 4;
                stopped += u64::from(kind > 1 && is_short);
                break;
            }
            refused += 1;
        }
        restored += u64::from(sessions[1].spent().restoring.operations > 0);
        let asks = random.below(6) == 0;
        let [free, less] = &mut sessions;
        alike(free, less, &graph, asks);
    }
    (refused, stopped, restored)
}
