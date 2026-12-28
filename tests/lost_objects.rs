#![cfg(feature = "compute")]
//! An object that the store lacks is never taken for something that does not exist.
use knotrail::{
    compute::{Absent, Call, Operations, Options, Refusal, Session},
    ordered2::{commit, merge, revert, Body, EdgeDecl, Edit, Graph, Merged, Store, Value, Verify},
    pin, Error, Id, Pin,
};

/// Enough for maps of several levels.
const NODES: Id = 900;
const LIMIT: usize = 100;

fn put(id: Id, n: u64) -> Edit {
    Edit::PutNode(id, Body::new("N", 1, &[("n", Value::Uint(n))]).unwrap())
}
fn reads(id: Id, target: Id) -> Edit {
    let edge = EdgeDecl {
        id: 10_000 + id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new("R", 1, &[]).unwrap(),
    };
    Edit::SetRow(id, vec![edge])
}
/// Every segment that was made, and the store with all of them.
struct Whole {
    store: Store<'static>,
    segments: Vec<(Pin, Vec<u8>)>,
}
impl Whole {
    fn add(&mut self, parents: &[Pin], edits: &[Edit]) -> Pin {
        let made = commit(&self.store, parents, edits).unwrap();
        let segment = made.segment();
        self.segments
            .push((segment.pin(), segment.bytes().to_vec()));
        made.admit(&mut self.store).unwrap()
    }
    fn without(&self, lost: usize) -> Store<'static> {
        let mut store = Store::new();
        let kept = self.segments.iter().enumerate();
        for (_, (pin, bytes)) in kept.filter(|(i, _)| *i != lost) {
            store.attach(bytes.clone(), *pin, Verify::Now).unwrap();
        }
        store
    }
}
struct History {
    whole: Whole,
    first: Pin,
    ours: Pin,
    theirs: Pin,
    /// In the history of ours.
    undone: Pin,
}
/// Two branches that merge cleanly, and something to take back in one of them.
fn history() -> History {
    let mut whole = Whole {
        store: Store::new(),
        segments: vec![],
    };
    let mut edits: Vec<Edit> = (1..=NODES).map(|id| put(id, id)).collect();
    edits.extend((2..=NODES).map(|id| reads(id, id - 1)));
    let first = whole.add(&[], &edits);
    let undone = whole.add(&[first], &[put(100, 0), reads(101, 1)]);
    let ours = whole.add(&[undone], &[put(400, 0), reads(401, 2)]);
    let theirs = whole.add(&[first], &[put(700, 0), reads(701, 3)]);
    History {
        whole,
        first,
        ours,
        theirs,
        undone,
    }
}
fn clean(merged: Result<Merged, Error>) -> Result<Pin, Error> {
    match merged? {
        Merged::Clean(commit) => Ok(commit.pin()),
        Merged::Conflicts(conflicts) => panic!("nothing is in conflict: {conflicts:?}"),
    }
}
/// The right answer, or that a part is lost. That a commit is not there may only be said
/// of one that was asked for.
fn agrees(found: Result<Pin, Error>, right: Pin, asked_is_there: bool) -> bool {
    match found {
        Ok(pin) => {
            assert_eq!(pin, right);
            false
        }
        Err(Error::Missing) => {
            assert!(!asked_is_there, "it is there and something else is lost");
            false
        }
        found => {
            assert_eq!(found, Err(Error::Incomplete));
            true
        }
    }
}
#[test]
fn a_lost_object_is_no_conflict() {
    let h = history();
    let merged = clean(merge(&h.whole.store, h.ours, h.theirs, LIMIT)).unwrap();
    let reverted = clean(revert(&h.whole.store, h.ours, h.undone, LIMIT)).unwrap();
    let (mut lost_in_merge, mut lost_in_revert) = (0, 0);
    for lost in 0..h.whole.segments.len() {
        let store = h.whole.without(lost);
        let has = |pins: &[Pin]| {
            let mut pins = pins.iter();
            pins.all(|pin| !matches!(Graph::open(&store, *pin), Err(Error::Missing)))
        };
        let found = clean(merge(&store, h.ours, h.theirs, LIMIT));
        lost_in_merge += usize::from(agrees(found, merged, has(&[h.ours, h.theirs])));
        let found = clean(revert(&store, h.ours, h.undone, LIMIT));
        lost_in_revert += usize::from(agrees(found, reverted, has(&[h.ours, h.undone])));
    }
    assert!(lost_in_merge > 0 && lost_in_revert > 0);
    // What really is not there is still said to be missing.
    let never = revert(&h.whole.store, h.theirs, h.undone, LIMIT).map(|_| ());
    assert_eq!(never, Err(Error::Missing));
}
#[test]
fn an_occurrence_in_a_lost_object_is_not_absent() {
    let h = history();
    let mut lost_ones = 0;
    for lost in 0..h.whole.segments.len() {
        let store = h.whole.without(lost);
        let Ok(graph) = Graph::open(&store, h.ours) else {
            continue;
        };
        for id in (1..=NODES).step_by(7) {
            match graph.occurrence(id) {
                Ok(found) => assert!(found.is_some(), "{id}"),
                Err(e) => {
                    assert_eq!(e, Error::Incomplete);
                    assert_eq!(graph.get(id), Err(Error::Incomplete));
                    lost_ones += 1;
                }
            }
        }
        assert!(!matches!(graph.occurrence(NODES + 1), Ok(Some(_))));
    }
    assert!(lost_ones > 0);
}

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
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        Ok(*call.observed.unwrap_or(&call.node.id))
    }
}
/// A session that ran on an earlier commit is told of a correction there with a store
/// that has lost a part of that commit.
#[test]
fn a_session_does_not_say_absent_of_what_the_store_lost() {
    let h = history();
    let (mut lost_ones, mut right) = (0, 0);
    for lost in 0..h.whole.segments.len() {
        let store = &h.whole.store;
        let early = Graph::open(store, h.undone).unwrap();
        let mut session = Session::new(Sums, &early, Options::DEFAULT).unwrap();
        session.observe(&early, [(1, 1)]).unwrap();
        let late = Graph::open(store, h.ours).unwrap();
        session.revise_from(&late, 1, None).unwrap();
        session.observe(&late, [(1, 2)]).unwrap();
        let less = h.whole.without(lost);
        let Ok(late) = Graph::open(&less, h.ours) else {
            continue;
        };
        for id in [1, 100, 101, 400, 700, NODES] {
            match session.intervene(&late, 0, id, Some(9)) {
                Ok(_) => right += 1,
                Err(Refusal::Graph(e)) => {
                    assert_eq!(e, Error::Incomplete);
                    lost_ones += 1;
                }
                Err(e) => panic!("{id}: {e:?}"),
            }
        }
    }
    assert!(lost_ones > 0 && right > 0, "{lost_ones} {right}");
    // With everything there, one that does not exist is absent by name.
    let graph = Graph::open(&h.whole.store, h.first).unwrap();
    let mut session = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, [(1, 1)]).unwrap();
    let node = NODES + 1;
    let absent = session.intervene(&graph, 0, node, Some(9)).unwrap_err();
    let expected = Absent::Occurrence { node, tick: 0 };
    assert_eq!(absent, Refusal::Absent(expected));
}
