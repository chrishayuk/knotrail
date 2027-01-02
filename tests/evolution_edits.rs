#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What edits do to the ticks after them, and what corrections of editors reach.
mod learning;

use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, body, build, wire, Blown, Toy, LEARNED, LIMITS, READER, SOURCE};

/// An editor that some graphs have and others do not.
const LATE: &str = "Late";

/// Its input is a script: 1 removes the reader of the sum, 2 breaks a rule, 3
/// and 4 make occurrence 8 read five or two ticks back, and 5 makes it an editor
/// that reads three ticks back and adds an occurrence when it sees 9.
struct Editor;
impl Operations for Editor {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        Toy::default().identity(v)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        Toy::default().delay(edge)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        Toy::default().run(call)
    }
}
impl Evolve for Editor {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1 || node.record.label == LATE
    }
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        match *value {
            1.0 => vec![
                Edit::SetRow(8, vec![]),
                Edit::SetRow(READER, vec![]),
                Edit::RemoveNode(READER),
            ],
            // Occurrence 5 still reads this one.
            2.0 => vec![Edit::RemoveNode(2)],
            3.0 => vec![Edit::SetRow(8, vec![wire(7, READER, 1.0, 5)])],
            4.0 => vec![Edit::SetRow(8, vec![wire(7, READER, 1.0, 2)])],
            5.0 => vec![
                Edit::PutNode(8, body(LATE, 0.0)),
                Edit::SetRow(8, vec![wire(7, READER, 1.0, 3)]),
            ],
            9.0 => vec![Edit::PutNode(LEARNED, body(SOURCE, 0.0))],
            _ => vec![],
        }
    }
}
#[test]
fn an_edit_that_does_not_apply_refuses_the_observation() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    e.observe(&mut store, []).unwrap();
    let refused = e.observe(&mut store, [(1, 2.0)]);
    assert!(matches!(refused, Err(Refusal::Graph(_))));
    assert_eq!((e.session().ticks(), e.session().revision()), (1, first));
    let refused = e.intervene(&mut store, 0, 1, Some(2.0));
    assert!(matches!(refused, Err(Refusal::Graph(_))));
    assert_eq!(e.session().value(0, 1), Some(&0.25));
    let ok = e.observe(&mut store, [(1, 7.0)]).unwrap();
    assert!(ok.commits.is_empty());
}
#[test]
fn a_long_delay_that_only_middle_ticks_have_is_followed() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for _ in 0..8 {
        e.observe(&mut store, []).unwrap();
    }
    e.intervene(&mut store, 6, 1, Some(4.0)).unwrap();
    e.intervene(&mut store, 4, 1, Some(3.0)).unwrap();
    // Tick 5 now reads tick 0, further back than any other tick reads.
    let before = *e.session().value(5, 8).unwrap();
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_ne!(before, 9.0);
    assert_eq!(e.session().value(5, 8), Some(&9.0));
}
#[test]
fn an_edit_can_remove_an_occurrence_from_the_next_tick_on() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for value in [0.0, 1.0, 0.0] {
        e.observe(&mut store, [(1, value)]).unwrap();
    }
    let there = |e: &Evolution<Editor>| [0, 1, 2].map(|t| e.session().value(t, READER).is_some());
    assert_eq!(there(&e), [true, true, false]);
    assert!(e.observe(&mut store, [(READER, 1.0)]).is_err());
    assert!(e.demand(&store, 2, [READER]).is_err());
    // Removing it a tick earlier takes the evidence of a later tick with it.
    e.intervene(&mut store, 1, READER, Some(5.0)).unwrap();
    assert!(e.intervene(&mut store, 0, 1, Some(1.0)).is_err());
    assert_eq!(there(&e), [true, true, false]);
    e.intervene(&mut store, 1, READER, None).unwrap();
    e.intervene(&mut store, 1, 1, Some(0.0)).unwrap();
    assert_eq!(there(&e), [true, true, true]);
}
/// Every source also edits the same row, each in its own way.
struct Rivals;
impl Operations for Rivals {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [4; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        Toy::default().identity(v)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        Toy::default().delay(edge)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        Toy::default().run(call)
    }
}
impl Evolve for Rivals {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == SOURCE
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        match *value {
            0.0 => vec![],
            v => vec![Edit::SetRow(READER, vec![wire(20 + node.id, 5, v, 0)])],
        }
    }
}
#[test]
fn rival_edits_apply_in_the_order_of_their_editors() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Rivals, &g, LIMITS).unwrap();
    // The order in which values are supplied must not matter.
    e.observe(&mut store, [(2, 7.0), (1, 3.0)]).unwrap();
    let uses = |store: &Store<'_>, e: &Evolution<Rivals>| {
        let g = Graph::open(store, e.session().revision()).unwrap();
        let row = g.row(READER).unwrap();
        let uses = row.uses().iter();
        uses.map(|e| (e.id, e.weight)).collect::<Vec<_>>()
    };
    assert_eq!(uses(&store, &e), [(22, 7.0)]);
    // Without the later rival the earlier one stands.
    e.intervene(&mut store, 0, 2, Some(0.0)).unwrap();
    assert_eq!(uses(&store, &e), [(21, 3.0)]);
}
#[test]
fn a_correction_that_teaches_nothing_new_leaves_later_ticks_alone() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for _ in 0..50 {
        e.observe(&mut store, []).unwrap();
    }
    // Occurrence 1 is the only editor, and it does not read this one.
    let evolved = e.intervene(&mut store, 10, 5, Some(9.0)).unwrap();
    assert!(evolved.commits.is_empty());
    assert_eq!(e.session().value(12, 8), Some(&9.0));
    assert_eq!(evolved.trace.outcome(10, 1), Outcome::NotExamined);
    let last = evolved.trace.events().map(|(tick, ..)| tick).max();
    // Occurrence 8 reads it two ticks back and 7 one tick after that.
    assert_eq!(last, Some(13));
}
#[test]
fn a_correction_reaches_editors_that_only_later_graphs_have() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for value in [0.0, 5.0, 0.0, 0.0, 0.0, 0.0] {
        e.observe(&mut store, [(1, value)]).unwrap();
    }
    assert_eq!(e.session().value(4, LEARNED), None);
    // Nothing at tick 0 or 1 learns from this. Occurrence 8 reads it at tick 3.
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_eq!(e.session().value(3, 8), Some(&9.0));
    assert_eq!(e.session().value(3, LEARNED), None);
    assert_eq!(e.session().value(4, LEARNED), Some(&0.0));
}
/// The same where an editor of the corrected tick proposes something first, which
/// changes no graph.
#[test]
fn a_correction_reaches_later_editors_past_one_that_changes_nothing() {
    let mut store = Store::new();
    let mut edits = base(0.0);
    edits.push(Edit::SetRow(READER, vec![wire(8, 1, 0.5, 0)]));
    let first = build(&mut store, &[], &edits);
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for value in [0.0, 5.0, 0.0, 0.0, 0.0, 0.0] {
        e.observe(&mut store, [(1, value)]).unwrap();
    }
    for released in [0, 6] {
        e.release(&store, released).unwrap();
        // Occurrence 1 has no edit for this. Occurrence 8 is an editor from tick 2 on
        // and sees half of it at tick 3.
        e.intervene(&mut store, 0, 1, Some(18.0)).unwrap();
        assert_eq!(e.session().value(3, 8), Some(&9.0));
        assert_eq!(e.session().value(3, LEARNED), None);
        assert_eq!(e.session().value(4, LEARNED), Some(&0.0));
        e.intervene(&mut store, 0, 1, None).unwrap();
        assert_eq!(e.session().value(4, LEARNED), None);
    }
}
/// An editor that a correction reaches is asked again, however many ticks lie between.
#[test]
fn a_correction_reaches_an_editor_many_ticks_later() {
    const DELAY: u64 = 10;
    let mut store = Store::new();
    let mut e = late(&mut store, DELAY);
    for _ in 0..DELAY + 4 {
        e.observe(&mut store, []).unwrap();
    }
    assert_eq!(e.session().value(DELAY + 1, LEARNED), None);
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_eq!(e.session().value(DELAY, 8), Some(&9.0));
    assert_eq!(e.session().value(DELAY, LEARNED), None);
    assert_eq!(e.session().value(DELAY + 1, LEARNED), Some(&0.0));
}
/// What an editor proposes once a correction has reached it is work of that correction,
/// also between ticks that teach the same as before.
#[test]
fn an_edit_that_a_correction_causes_later_is_its_own_work() {
    const DELAY: u64 = 10;
    let mut store = Store::new();
    let mut e = late(&mut store, DELAY);
    for _ in 0..DELAY + 4 {
        e.observe(&mut store, []).unwrap();
    }
    let edits = |e: &Evolution<Editor>| e.session().spent().logical.edits;
    // Nobody proposes anything for this one.
    e.intervene(&mut store, 0, READER, Some(7.0)).unwrap();
    assert_eq!(edits(&e), 0);
    e.change_options(|options| options.budget.logical.edits = 0);
    let refused = e.intervene(&mut store, 0, READER, Some(9.0));
    let is_edits = |refused: &Refusal<_>| {
        matches!(refused, Refusal::Budget(Measure::Logical, Resource::Edits))
    };
    assert!(refused.is_err_and(|why| is_edits(&why)));
    e.change_options(|options| options.budget.logical.edits = 1);
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_eq!(edits(&e), 1);
}
/// The base graph, in which occurrence 8 is an editor that reads so many ticks back.
fn late(store: &mut Store<'_>, delay: u64) -> Evolution<Editor> {
    let mut edits = base(0.0);
    edits.extend([
        Edit::PutNode(8, body(LATE, 0.0)),
        Edit::SetRow(8, vec![wire(7, READER, 1.0, delay)]),
    ]);
    let first = build(store, &[], &edits);
    let graph = Graph::open(store, first).unwrap();
    Evolution::new(Editor, &graph, LIMITS).unwrap()
}
/// More commits than a session knows the differences of. Each tick reads another row than
/// the one before, and a correction asks for the rows of old ones.
#[test]
fn corrections_are_right_past_the_commits_that_are_known() {
    const TICKS: u64 = 100;
    // Occurrence 8 reads five ticks back after a 3, and two after a 4.
    let script = |tick: u64| (1, [3.0, 3.0, 4.0, 3.0, 4.0, 4.0, 4.0][tick as usize % 7]);
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let start = |store: &Store<'_>| {
        let graph = Graph::open(store, first).unwrap();
        Evolution::new(Editor, &graph, LIMITS).unwrap()
    };
    let mut e = start(&store);
    for tick in 0..TICKS {
        e.observe(&mut store, [script(tick)]).unwrap();
    }
    let given = |tick| 100.0 + tick as f64;
    for tick in 0..TICKS {
        e.intervene(&mut store, tick, READER, Some(given(tick)))
            .unwrap();
    }
    let mut cold = start(&store);
    for tick in 0..TICKS {
        cold.observe(&mut store, [script(tick)]).unwrap();
        cold.intervene(&mut store, tick, READER, Some(given(tick)))
            .unwrap();
    }
    for tick in 0..TICKS {
        let [is, right] = [&e, &cold].map(Evolution::session);
        assert_eq!(is.revision_at(tick), right.revision_at(tick), "{tick}");
        for node in [5, 7, 8] {
            let at = format!("{node} at {tick}");
            assert_eq!(is.value(tick, node), right.value(tick, node), "{at}");
        }
    }
}
