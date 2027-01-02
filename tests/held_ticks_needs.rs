#![cfg(feature = "compute")]
//! Who pays for a result that a restoration needs and the call needs as well.
//!
//! Results that were dropped are restored, and that can take results that were
//! released. The call pays for those only if it needs them itself, also if it finds
//! that out later than the restoration does. The graphs are random and their uses
//! reach back, so that both ways to a result differ in length.
#[path = "random/xorshift_high.rs"]
mod random;

use knotrail::{
    compute::{Call, Evaluation, Operations, Options, Refusal, Schedule, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    pin, Id, Pin,
};
use random::Random;

const GRAPHS: u64 = 400;
const NODES: u64 = 12;
const CALLS: usize = 40;
const LONGEST: u64 = 3;

/// Adds up what it reads and what was observed. The port says how far back.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.port)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        let sum = read.fold(call.node.id, |sum, v| sum.wrapping_mul(31).wrapping_add(*v));
        Ok(sum.wrapping_add(call.observed.copied().unwrap_or(0)))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
/// The occurrence at a place in the order of a tick. So an input can have a higher id
/// than its reader, and be looked at after it.
fn id_of(position: u64) -> Id {
    position * 7 % (NODES + 1)
}
fn graph(r: &mut Random) -> (Store<'static>, Pin) {
    let body = || Body::new("Sums", 1, &[]).unwrap();
    let mut edits: Vec<_> = (1..=NODES).map(|id| Edit::PutNode(id, body())).collect();
    for position in 1..=NODES {
        let id = id_of(position);
        let uses = (0..r.draw() % 4).map(|slot| {
            let back = r.draw() % (LONGEST + 1);
            // Within a tick only what comes before it, so that there is no loop.
            let targets = if back == 0 { position - 1 } else { NODES };
            let target = (targets > 0).then(|| id_of(1 + r.draw() % targets))?;
            Some(EdgeDecl {
                id: 100 * id + slot,
                target,
                port: back as _,
                weight: 1.0,
                body: body(),
            })
        });
        edits.push(Edit::SetRow(id, uses.flatten().collect()));
    }
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    (store, first)
}
#[test]
fn a_call_pays_for_what_it_needs_itself() {
    let (mut restored, mut refused, mut asked) = (0, 0, 0);
    for seed in 1..=GRAPHS {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x7E);
        let (store, first) = graph(&mut r);
        let graph = Graph::open(&store, first).unwrap();
        let mut pair = [1, u64::MAX].map(|held_ticks| {
            let options = Options {
                held_ticks,
                ..Options::DEFAULT
            };
            Session::new(Sums, &graph, options).unwrap()
        });
        for call in 0..CALLS {
            let at = || format!("seed {seed} call {call}");
            let ticks = pair[0].ticks();
            let evaluation = [Evaluation::Eager, Evaluation::OnDemand][(r.draw() % 2) as usize];
            let schedule = [Schedule::Waves, Schedule::OneByOne][(r.draw() % 2) as usize];
            let operations = if r.draw().is_multiple_of(6) {
                r.draw() % 30
            } else {
                1 << 20
            };
            let choice = r.draw() % 10;
            let (tick, node, value) = (r.draw() % ticks.max(1), 1 + r.draw() % NODES, r.draw());
            let wanted: Vec<Id> = (1..=NODES).filter(|_| r.draw().is_multiple_of(4)).collect();
            let ends = pair.each_mut().map(|session| {
                session.change_options(|o| {
                    (o.evaluation, o.schedule) = (evaluation, schedule);
                    o.operations = operations as usize;
                });
                let done = match choice {
                    _ if ticks == 0 => session.observe(&graph, [(node, value)]),
                    0..=3 => session.observe(&graph, (1..=NODES).map(|id| (id, value ^ id))),
                    4 => session.intervene(&graph, tick, node, Some(value)),
                    5 | 6 => {
                        session.release(&graph, tick).unwrap();
                        return (None, None);
                    }
                    _ => session.demand(&graph, tick, wanted.iter().copied()),
                };
                (Some(done.map(drop)), Some(session.spent()))
            });
            let [(one, spent), (other, spent_there)] = ends;
            let (Some(one), Some(other)) = (one, other) else {
                continue;
            };
            let is_refused = matches!(one, Err(Refusal::Limit));
            assert_eq!(format!("{one:?}"), format!("{other:?}"), "{}", at());
            let (spent, spent_there) = (spent.unwrap(), spent_there.unwrap());
            refused += usize::from(is_refused);
            if !is_refused {
                assert_eq!(spent.logical, spent_there.logical, "{}", at());
            }
            assert_eq!(spent_there.restoring.operations, 0);
            restored += usize::from(spent.restoring.operations > 0);
            asked += usize::from(spent.restoring.operations > 0 && spent.logical.operations > 0);
            // One that is not dropped says the same in both, and is in doubt in both.
            for tick in 0..pair[0].ticks() {
                for id in 1..=NODES {
                    let [here, there] = pair.each_ref().map(|s| s.value(tick, id));
                    if here.is_some() {
                        assert_eq!(here, there, "{} tick {tick} node {id}", at());
                    }
                }
            }
        }
    }
    println!("restored {restored}, with work of the call {asked}, refused {refused}");
    assert!(restored > 500 && asked > 300 && refused > 300);
}
