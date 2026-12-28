#![cfg(feature = "compute")]
//! An evolution that computes with each change computes what the change affects.
//! What was given up or has only been resumed waits until something needs it.
mod learning;
#[cfg(feature = "sqlite")]
#[path = "saved/shelf.rs"]
mod shelf;

use knotrail::{compute::*, ordered2::*};
use learning::{base, body, build, wire, Toy, LIMITS, SOURCE};
use std::sync::atomic::Ordering::Relaxed;

const TICKS: u64 = 60;
/// Everything before this is given up.
const KEPT: u64 = 50;
/// Given another number at every tick, for an occurrence that nobody reads. So
/// nothing later needs what that one was.
const NUMBER: u64 = 50;
const UNREAD: u64 = 51;
/// More than one tick takes and fewer than there are ticks.
const FEW: usize = 40;
/// A learner proposes the same for these each time.
fn given(tick: u64) -> [(u64, f64); 3] {
    [(1, 0.125), (2, (tick % 2) as f64), (NUMBER, tick as f64)]
}

fn learned(store: &mut Store<'_>) -> Evolution<Toy> {
    let mut edits = base(0.0);
    edits.extend([
        Edit::PutNode(NUMBER, body(SOURCE, 0.0)),
        Edit::PutNode(UNREAD, body("Sum", 0.0)),
        Edit::SetRow(UNREAD, vec![wire(500, NUMBER, 1.0, 0)]),
    ]);
    let first = build(store, &[], &edits);
    let graph = Graph::open(store, first).unwrap();
    let mut evolution = Evolution::new(Toy::default(), &graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        evolution.observe(store, given(tick)).unwrap();
    }
    evolution
}
fn runs(evolution: &Evolution<Toy>) -> usize {
    evolution.session().operations().runs.swap(0, Relaxed)
}
/// Every result from a tick on is there.
fn holds(evolution: &Evolution<Toy>, store: &Store<'_>, from: u64) -> bool {
    let session = evolution.session();
    (from..session.ticks()).all(|tick| {
        let graph = Graph::open(store, session.revision_at(tick).unwrap()).unwrap();
        let nodes = graph.nodes().unwrap();
        nodes
            .iter()
            .all(|node| session.value(tick, node.id).is_some())
    })
}
#[test]
fn a_change_does_not_compute_again_what_was_released() {
    let mut store = Store::new();
    let mut evolution = learned(&mut store);
    // The results that the release dropped are not to be found elsewhere.
    evolution.change_options(|options| options.remembered = 0);
    evolution.release(&store, KEPT).unwrap();
    runs(&evolution);

    evolution.observe(&mut store, given(TICKS)).unwrap();
    assert!(runs(&evolution) < FEW);
    assert!(holds(&evolution, &store, KEPT));
    evolution
        .intervene(&mut store, TICKS, NUMBER, Some(3.0))
        .unwrap();
    assert!(runs(&evolution) < FEW);
    assert!(holds(&evolution, &store, KEPT));
    // A change in what was given up brings back all that it affects.
    assert_eq!(evolution.session().value(1, UNREAD), None);
    evolution
        .intervene(&mut store, 1, NUMBER, Some(3.0))
        .unwrap();
    assert_eq!(evolution.session().value(1, UNREAD), Some(&3.0));
    assert_eq!(evolution.session().value(2, UNREAD), None);
    runs(&evolution);

    evolution.settle(&store).unwrap();
    assert!(runs(&evolution) > FEW);
    assert!(holds(&evolution, &store, 0));
}
/// What was given up says the same as before. So a change in the past computes only
/// what it reaches, whatever lies between it and the last tick.
#[test]
fn a_change_in_the_past_costs_the_same_however_far_back() {
    let mut store = Store::new();
    let mut evolution = learned(&mut store);
    let tip = evolution.session().revision();
    evolution.change_options(|options| options.remembered = 0);
    let mut change = |tick, number| {
        evolution.release(&store, KEPT).unwrap();
        runs(&evolution);
        evolution
            .intervene(&mut store, tick, NUMBER, Some(number))
            .unwrap();
        assert_eq!(evolution.session().value(tick, UNREAD), Some(&number));
        // No learner was asked again.
        for later in 0..KEPT {
            assert_eq!(evolution.session().value(later, 4), None, "{later}");
        }
        let spent = evolution.session().spent();
        assert_eq!(evolution.session().revision(), tip);
        (runs(&evolution), spent.logical, spent.physical)
    };
    let far = change(1, 3.0);
    assert_eq!(far, change(KEPT - 2, 4.0));
    assert!(far.0 <= 2, "{}", far.0);
    evolution.settle(&store).unwrap();
    assert!(evolution.check(&store, 0..TICKS).unwrap().is_clean());
}
/// Whoever suspects what was learned starts again from the same commit.
#[test]
fn starting_again_from_the_same_commit_learns_everything_again() {
    let mut store = Store::new();
    let mut evolution = learned(&mut store);
    let first = evolution.session().revision_at(0).unwrap();
    let tip = evolution.session().revision();
    evolution.change_options(|options| {
        options.remembered = 0;
        options.evaluation = Evaluation::OnDemand;
    });
    evolution.release(&store, TICKS).unwrap();
    evolution.rebase(&mut store, first).unwrap();
    let session = evolution.session();
    assert!((0..TICKS).all(|tick| session.value(tick, 4).is_some()));
    assert_eq!(session.revision(), tip);
}
/// Something was observed for an occurrence that a learner had added. A change after
/// which it is never added is refused, also if everything was given up.
#[test]
fn a_change_does_not_leave_evidence_without_its_occurrence() {
    const ADDED: u64 = 104;
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let mut evolution = Evolution::new(Toy::default(), &graph, LIMITS).unwrap();
    evolution.observe(&mut store, [(1, 0.125)]).unwrap();
    let given = [(1, 0.125), (ADDED, 9.0)];
    evolution.observe(&mut store, given).unwrap();
    let tip = evolution.session().revision();
    for before in [0, 2] {
        evolution.release(&store, before).unwrap();
        let refused = evolution.intervene(&mut store, 0, 1, Some(0.0));
        assert!(matches!(refused, Err(Refusal::Stranded(ADDED))));
        assert_eq!(evolution.session().revision(), tip);
    }
}
/// The archive keeps no results, so whatever is computed runs.
#[cfg(feature = "sqlite")]
#[test]
fn the_first_tick_after_a_restart_does_not_compute_the_past() {
    use std::{env, fs, process};
    struct Bits;
    impl Codec for Bits {
        type Value = f64;
        fn version(&self) -> knotrail::Pin {
            knotrail::pin(b"binary64, little endian")
        }
        fn encode(&self, value: &f64) -> Vec<u8> {
            value.to_le_bytes().to_vec()
        }
        fn decode(&self, bytes: &[u8]) -> Option<f64> {
            Some(f64::from_le_bytes(bytes.try_into().ok()?))
        }
    }
    let file = env::temp_dir().join(format!("knotrail-rest-{}", process::id()));
    let mut store = Store::new();
    let mut unsaved = learned(&mut store);
    let archive = shelf::Shelf::open(&file, Bits, 0);
    archive
        .save_evolution("rest", &store, &mut unsaved)
        .unwrap();

    let resumed = archive.resume_evolution("rest", Toy::default(), &mut store, LIMITS);
    let mut resumed = resumed.unwrap().unwrap();
    // Those that count need every tick before, and so do editors.
    runs(&resumed);
    for evolution in [&mut resumed, &mut unsaved] {
        evolution.observe(&mut store, given(TICKS)).unwrap();
    }
    assert_eq!(resumed.session().value(TICKS - 1, UNREAD), None);
    assert!(holds(&resumed, &store, TICKS));
    runs(&resumed);
    for evolution in [&mut resumed, &mut unsaved] {
        evolution.observe(&mut store, given(TICKS + 1)).unwrap();
    }
    assert!(runs(&resumed) < FEW);
    resumed.settle(&store).unwrap();
    assert_eq!(resumed.session().revision(), unsaved.session().revision());
    for tick in 0..resumed.session().ticks() {
        let sessions = [&resumed, &unsaved].map(|e| e.session().cause(tick, UNREAD));
        assert_eq!(sessions[0], sessions[1]);
    }
    fs::remove_file(&file).unwrap();
}
