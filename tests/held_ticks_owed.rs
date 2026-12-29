#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A refused call leaves alone who pays for what is lost, also what it had computed by then.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::sync::Arc;

const NODES: Id = 6;
const TICKS: u64 = 10;
const ROOMY: u64 = 1 << 24;

/// Adds what it reads to its own number or what was observed.
struct Sums;
impl Operations for Sums {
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
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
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
/// Each reads the one before it, and the second also itself at the tick before.
fn edits() -> Vec<Edit> {
    let body = || Body::new("Sums", 1, &[]).unwrap();
    let read = |id, target, port| EdgeDecl {
        id,
        target,
        port,
        weight: 1.0,
        body: body(),
    };
    let nodes = (1..=NODES).map(|id| Edit::PutNode(id, body()));
    let rows = (2..=NODES).map(|id| {
        let mut row = vec![read(100 + id, id - 1, 0)];
        if id == 2 {
            row.push(read(200, id, 1));
        }
        Edit::SetRow(id, row)
    });
    nodes.chain(rows).collect()
}
fn see(session: &Session<Sums>) -> Vec<(Option<Status<'_, u64>>, Option<Pin>)> {
    let places = (0..TICKS).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let seen = places.map(|(tick, id)| (session.status(tick, id), session.cause(tick, id)));
    seen.collect()
}
/// Something was in doubt when it was saved, the list of that is gone, and another session
/// needed the room of the results. So nobody can tell what is lost and what was in doubt.
#[test]
fn a_refused_call_leaves_what_is_owed_as_it_was() {
    let dir = Scratch::new();
    let file = dir.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &edits()).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let graph = Graph::open(&store, first.pin()).unwrap();

    let mut session = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
    for tick in 0..TICKS {
        session.observe(&graph, [(1, 1000 * tick)]).unwrap();
    }
    session.change_options(|options| options.evaluation = Evaluation::OnDemand);
    session.intervene(&graph, TICKS - 1, 1, Some(5)).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
    sessions.save(&mut repo, "one", &mut session).unwrap();
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("DROP TABLE knotrail_dropped").unwrap();
    let mut other = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
    let narrow = Arc::new(Sessions::of(&mut repo, Plain, 0).unwrap());
    narrow.save(&mut repo, "other", &mut other).unwrap();

    let options = Options {
        held_ticks: 3,
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let open = || {
        let opened = sessions.open(&repo, "one", Sums, &store, options.clone());
        opened.unwrap().unwrap()
    };
    let mut refused = 0;
    for tick in [TICKS / 2, TICKS - 1] {
        let mut whole = open();
        assert!(whole.owes());
        whole.demand(&graph, tick, [NODES]).unwrap();
        for operations in 0.. {
            let mut opened = open();
            let physical = Work {
                operations,
                ..Work::UNLIMITED
            };
            opened.change_options(|options| options.budget.physical = physical);
            if opened.demand(&graph, tick, [NODES]).is_ok() {
                break;
            }
            refused += 1;
            assert_eq!(see(&opened), see(&open()), "{tick} {operations}");
            opened.change_options(|options| options.budget = Budget::UNLIMITED);
            opened.demand(&graph, tick, [NODES]).unwrap();
            assert_eq!(opened.spent().logical, whole.spent().logical);
        }
    }
    assert!(refused > 10, "{refused}");
}
