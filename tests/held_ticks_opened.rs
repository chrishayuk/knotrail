#![cfg(all(feature = "compute", feature = "sqlite"))]
//! **A correction far back after an opening costs what the history is long, not more.** The
//! session does not know then which operations have run at the ticks that it does not hold.
//! Nobody chooses here what he reads. For those who do, see `held_ticks_again`.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::sync::Arc;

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
/// The delay of a use is its port.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        edge.port.into()
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        let sum = read.fold(call.node.id, |sum, x| sum.wrapping_mul(31).wrapping_add(*x));
        Ok(sum.wrapping_add(call.observed.copied().unwrap_or(0)))
    }
}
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
/// So that an input can have a higher ID than who reads it.
fn id_of(position: u64) -> Id {
    position * 7 % (NODES + 1)
}
fn random_edits(r: &mut Random) -> Vec<Edit> {
    let body = |label: &str| Body::new(label, 1, &[]).unwrap();
    let nodes = (1..=NODES).map(|id| Edit::PutNode(id, body("Sum")));
    let mut edits: Vec<_> = nodes.collect();
    for position in 1..=NODES {
        let id = id_of(position);
        let uses = (0..1 + r.draw() % 3).filter_map(|slot| {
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
    edits
}
/// What a change of everything at the second tick and a demand of the last one take after an
/// opening, without a limit and with one, as operations in all.
fn corrected(seed: u64, ticks: u64, evaluation: Evaluation) -> [u64; 2] {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x3B);
    let dir = Scratch::new();
    let mut repo = Repository::create(&dir.0.join("graph"), Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &random_edits(&mut r)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let graph = Graph::open(&store, first.pin()).unwrap();
    let seed = r.draw();
    let done = [u64::MAX, LONGEST + 2].map(|held_ticks| {
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        let mut r = Random(seed);
        let mut session = Session::new(Sums, &graph, options.clone()).unwrap();
        for _ in 0..ticks {
            let seen: Vec<_> = (1..=NODES).map(|id| (id, r.draw())).collect();
            session.observe(&graph, seen).unwrap();
        }
        let name = format!("held {held_ticks}");
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, 1 << 24).unwrap());
        sessions.save(&mut repo, &name, &mut session).unwrap();
        let opened = sessions.open(&repo, &name, Sums, &store, options);
        let mut session = opened.unwrap().unwrap();
        session.change_options(|options| options.evaluation = evaluation);
        let mut spent = vec![];
        for id in 1..=NODES {
            session.intervene(&graph, 1, id, Some(id * 77)).unwrap();
            spent.push(session.spent());
        }
        session.demand(&graph, ticks - 1, 1..=NODES).unwrap();
        spent.push(session.spent());
        let last = (1..=NODES).map(|id| session.value(ticks - 1, id).copied());
        let last: Vec<_> = last.collect();
        let logical: Vec<_> = spent.iter().map(|spent| spent.logical).collect();
        let all = spent.iter();
        let all = all.map(|s| s.logical.operations + s.restoring.operations);
        (last, logical, all.sum())
    });
    assert_eq!(done[0].0, done[1].0, "{ticks} ticks, {seed}");
    assert_eq!(done[0].1, done[1].1, "{ticks} ticks, {seed}");
    done.map(|(_, _, all)| all)
}
#[test]
fn a_correction_after_an_opening_grows_no_faster_than_the_history() {
    // One change of each occurrence if each is followed at once, and one for all if not.
    let on_demand = [30, 100, 300].map(|ticks| (Evaluation::OnDemand, 1, 30, ticks));
    let at_once = [30, 100].map(|ticks| (Evaluation::Eager, NODES, 10, ticks));
    for (evaluation, changes, graphs, ticks) in on_demand.into_iter().chain(at_once) {
        let mut all: Vec<_> = (1..=graphs)
            .map(|seed| corrected(seed, ticks, evaluation))
            .collect();
        all.sort_unstable_by_key(|both| both[1]);
        let (middle, last) = (all[all.len() / 2], all[all.len() - 1]);
        println!("{evaluation:?}, {ticks} ticks: median {middle:?} most {last:?}");
        assert!(last[1] <= 2 * changes * NODES * ticks, "{ticks}");
    }
}
