//! What was asked for is lost on purpose, as by a fault in how it is kept. Each check behind
//! that is tried alone: while it is kept, nobody would notice if one of them were gone.
use super::super::{
    log::short_way::learning::{base, build, Toy, LIMITS},
    step::Done,
    *,
};
use crate::ordered2::{Graph, Store};
use crate::{Id, Pin};

/// When it is lost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum When {
    /// Before the session looks whether it is there.
    Unchecked,
    /// The same for the last of several only.
    LastUnchecked,
    /// After that, and before whoever asked reads it.
    Checked,
}
impl<O: Operations> Session<O> {
    pub(super) fn lose(&mut self, when: When) {
        if when == When::Unchecked && self.loses == Some(When::LastUnchecked) {
            let mut asked = self.state.take_asked();
            asked.pop_last();
            self.state.hand_out(asked);
        }
        if self.loses == Some(when) {
            self.state.forget_asked();
        }
    }
}
const TICKS: u64 = 8;
/// Behind what is held.
const BACK: u64 = 2;
const EDITOR: Id = 4;

fn learned(store: &mut Store<'static>, held_ticks: u64) -> Evolution<Toy> {
    let first = build(store, &[], &base(0.0));
    let options = Options {
        held_ticks,
        ..LIMITS
    };
    let graph = Graph::open(store, first).unwrap();
    let mut e = Evolution::new(Toy::default(), &graph, options).unwrap();
    for tick in 0..TICKS {
        let value = tick as f64 * 0.375;
        e.observe(store, [(1, value), (2, 3.0 - value)]).unwrap();
    }
    assert_eq!(e.session().held_from() > BACK, held_ticks < u64::MAX);
    e
}
fn commits(e: &Evolution<Toy>) -> Vec<Pin> {
    let all = 0..e.session().ticks();
    let ran = all.map(|tick| e.session().revision_at(tick).unwrap());
    ran.chain([e.session().revision()]).collect()
}
/// An editor whose result is lost is none that waits. The call is refused and changes nothing.
#[test]
fn an_evolution_leaves_out_no_edits_of_a_lost_editor() {
    for when in [When::Unchecked, When::Checked] {
        let mut store = Store::new();
        let mut e = learned(&mut store, 1);
        let before = commits(&e);
        e.session_mut().loses = Some(when);
        let done = e.intervene(&mut store, BACK, 1, Some(0.125));
        assert!(
            matches!(done, Err(Refusal::Stuck { .. })),
            "{when:?}: {done:?}"
        );
        assert_eq!(commits(&e), before, "{when:?}");
        e.session_mut().loses = None;
        e.intervene(&mut store, BACK, 1, Some(0.125)).unwrap();
        assert_ne!(commits(&e), before, "nothing was learned from it");
    }
}
/// Whoever demands a result has it or is told that it cannot be had.
#[test]
fn a_demand_does_not_answer_without_what_it_was_asked_for() {
    let mut store = Store::new();
    let mut e = learned(&mut store, 1);
    let session = e.session_mut();
    let graph = Graph::named(&store, session.revision()).unwrap();
    session.loses = Some(When::Unchecked);
    let done = session.demand(&graph, BACK, [EDITOR]);
    let stuck = Refusal::Stuck {
        node: EDITOR,
        tick: BACK,
    };
    assert_eq!(done.map(drop), Err(stuck));
    session.loses = None;
    session.demand(&graph, BACK, [EDITOR]).unwrap();
    assert!(session.value(BACK, EDITOR).is_some());
}
/// It has all of them, and not only the first.
#[test]
fn a_demand_looks_at_each_that_it_was_asked_for() {
    let mut store = Store::new();
    let mut e = learned(&mut store, 1);
    let session = e.session_mut();
    let graph = Graph::named(&store, session.revision()).unwrap();
    let asked = [1, 2, EDITOR];
    session.loses = Some(When::LastUnchecked);
    let stuck = Refusal::Stuck {
        node: EDITOR,
        tick: BACK,
    };
    let done = session.demand(&graph, BACK, asked);
    assert_eq!(done.map(drop), Err(stuck));
    session.loses = None;
    session.demand(&graph, BACK, asked).unwrap();
    assert!(asked.iter().all(|id| session.value(BACK, *id).is_some()));
}
/// A result that is lost before a change and after it is not the same one.
#[test]
fn what_is_lost_shows_nothing_that_could_be_compared() {
    let mut store = Store::new();
    let e = learned(&mut store, 1);
    let place = (BACK, EDITOR);
    assert!(e.session().state.is_lost(place));
    let shown = e.session().shown(place);
    assert!(matches!(shown, Err(Refusal::Stuck { .. })));
}
/// A result as a call hands it out, for a place where it is wrong.
fn handed(of: Id) -> Box<Done<<Toy as Operations>::Value>> {
    let mut store = Store::new();
    let mut e = learned(&mut store, 1);
    let graph = Graph::named(&store, e.session().revision_at(BACK).unwrap()).unwrap();
    let session = e.session_mut();
    session.establish(&graph, BACK, [of]).unwrap();
    session.window.fresh.get(&(BACK, of)).unwrap().clone()
}
/// A call establishes one tick after another in the same window. What it handed out for one
/// step says nothing in the next, also if that asks for the same tick.
#[test]
fn what_one_step_was_handed_does_not_answer_the_next() {
    const OTHER: Id = 2;
    let mut store = Store::new();
    let mut e = learned(&mut store, u64::MAX);
    let graph = Graph::named(&store, e.session().revision_at(BACK).unwrap()).unwrap();
    let session = e.session_mut();
    // As in the middle of a call: the tick is behind what is held, and still there.
    session.options.held_ticks = 1;
    let place = (BACK, OTHER);
    let right = session.value(BACK, OTHER).copied().unwrap();
    let wrong = handed(EDITOR);
    assert_ne!(wrong.kept.value(), Some(&right));
    session.window.handed.insert(place, wrong);
    session.establish(&graph, BACK, [OTHER]).unwrap();
    // Only what was handed out is left when the call drops the tick.
    session.drop_old();
    assert_eq!(session.value(BACK, OTHER), Some(&right));
}
/// A change that reaches a result in the middle of a call ends what was handed out of it.
#[test]
fn a_change_ends_what_was_handed_out() {
    let mut store = Store::new();
    let mut e = learned(&mut store, 1);
    let session = e.session_mut();
    let place = (BACK, EDITOR);
    session.window.handed.insert(place, handed(EDITOR));
    assert!(session.window.placed(place).is_some());
    session.mark([place]);
    assert!(session.window.placed(place).is_none());
}
