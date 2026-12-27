//! An imported program runs on Knotrail's own engine.
mod small;
mod support;
use knotrail::{
    compute::{Budget, Measure, Options, Refusal, Resource, Work},
    ordered2::Store,
    snapshot::Id,
};
use knotrail_import::{
    names::role, segment_id, tensor_id, Executable, Imported, Mismatch, Tick, Unfit,
};
use knotrail_vindex3::Container;
use small::*;
use std::sync::Arc;
use support::*;

const TOKENS: [(Id, Held); 2] = [(1, Held::Row(1)), (2, Held::Row(0))];
/// Worked out by hand: [3, 4] + [1, 2] + [3, 4], halved, times the matrix.
const ANSWER: [f32; 2] = [3.5, -3.25];

fn expected(values: &[f32]) -> [u8; 32] {
    knotrail::snapshot::pin(&floats(values))
}
#[test]
fn a_program_qualifies_only_on_the_right_results() {
    let dir = Fixture::new().write();
    let container = Container::open(&dir.0).unwrap();
    container.verify().unwrap();
    let mut store = Store::new();
    let commit = declare(&mut store, &[], container.model());
    let graph = open(&store, commit);
    let provider = Small::new(&[(container.model(), &dir.0)]);
    let ready = Executable::new(&graph, provider).unwrap();
    assert_eq!(ready.output(), 5);

    let history = |answer: &[f32]| {
        vec![
            Tick {
                observed: TOKENS.to_vec(),
                expected: vec![(3, expected(&[7.0, 10.0])), (5, expected(answer))],
            },
            Tick {
                observed: vec![(1, Held::Row(0)), (2, Held::Row(0))],
                expected: vec![(5, expected(&[1.5, -2.25]))],
            },
        ]
    };
    let one = ready.qualify(&graph, LIMITS, history(&ANSWER)).unwrap();
    assert_eq!((one.checked, one.state), (3, graph.state()));
    let three = Options {
        workers: 3,
        ..LIMITS
    };
    assert_eq!(ready.qualify(&graph, three, history(&ANSWER)), Ok(one));

    let off = f32::from_bits(ANSWER[1].to_bits() + 1);
    let last_bit = ready.qualify(&graph, LIMITS, history(&[ANSWER[0], off]));
    let found = Some(expected(&ANSWER));
    let (tick, node) = (0, 5);
    assert_eq!(last_bit, Err(Mismatch::Differs { tick, node, found }));
    let nothing = vec![Tick {
        observed: TOKENS.to_vec(),
        expected: vec![],
    }];
    let nothing = ready.qualify(&graph, LIMITS, nothing);
    assert_eq!(nothing, Err(Mismatch::NothingExpected));
}
#[test]
fn new_weights_rerun_only_what_reads_them() {
    let first = Fixture::new();
    let mut second = Fixture::new();
    second.segments[1].payload = floats(&[2.0, 0.0, 0.5, -1.0]);
    let (a, b) = (first.write(), second.write());
    let (old, new) = (
        Container::open(&a.0).unwrap(),
        Container::open(&b.0).unwrap(),
    );
    let provider = Small::new(&[(old.model(), &a.0), (new.model(), &b.0)]);
    let mut store = Store::new();
    let before = declare(&mut store, &[], old.model());
    let after = declare(&mut store, &[before], new.model());
    let (before, after) = (open(&store, before), open(&store, after));

    let mut warm = Executable::new(&before, provider.clone())
        .unwrap()
        .start(&before, LIMITS)
        .unwrap();
    warm.observe(&before, TOKENS).unwrap();
    assert_eq!(warm.demand(&before, 0, [5]).unwrap().ran(), 5 + 2 + 2);
    let ready = Executable::new(&after, provider).unwrap();
    warm.revise(&after).unwrap();
    let trace = warm.demand(&after, 0, [5]).unwrap();
    // The segment, its tensor and the one operation that uses it.
    let ran: Vec<Id> = trace.costs().map(|(_, id, _)| id).collect();
    let mut affected = vec![5, segment_id(HEAD), tensor_id(HEAD, "w")];
    affected.sort_unstable();
    assert_eq!(ran, affected);

    let mut cold = ready.start(&after, LIMITS).unwrap();
    cold.observe(&after, TOKENS).unwrap();
    cold.demand(&after, 0, [5]).unwrap();
    assert_eq!(warm.value(0, 5), Some(&Held::Vector(vec![7.0, -3.25])));
    assert_eq!(warm.value(0, 5), cold.value(0, 5));
    assert_eq!(warm.cause(0, 5), cold.cause(0, 5));
    // The other state is not what was checked.
    assert!(ready.start(&before, LIMITS).is_err());
}
#[test]
fn budgets_and_stops_apply_to_imported_programs() {
    let dir = Fixture::new().write();
    let container = Container::open(&dir.0).unwrap();
    let mut store = Store::new();
    let commit = declare(&mut store, &[], container.model());
    let graph = open(&store, commit);
    let ready = Executable::new(&graph, Small::new(&[(container.model(), &dir.0)])).unwrap();
    let mut session = ready.start(&graph, LIMITS).unwrap();
    session.observe(&graph, TOKENS).unwrap();
    // Two lookups and one product read a tensor of 16 bytes each.
    let budget = |cost| Budget {
        logical: Work {
            cost,
            ..Work::UNLIMITED
        },
        ..Budget::UNLIMITED
    };
    session.change_options(|o| o.budget = budget(3 * 16 - 1));
    let refused = session.demand(&graph, 0, [5]).unwrap_err();
    assert_eq!(refused, Refusal::Budget(Measure::Logical, Resource::Cost));
    session.change_options(|o| {
        o.budget = Budget {
            stop: Some(Arc::new(|| true)),
            ..Budget::UNLIMITED
        }
    });
    assert_eq!(
        session.demand(&graph, 0, [5]).unwrap_err(),
        Refusal::Stopped
    );
    assert_eq!(session.value(0, 5), None);
    session.change_options(|o| o.budget = budget(3 * 16));
    session.demand(&graph, 0, [5]).unwrap();
    assert_eq!(session.value(0, 5), Some(&Held::Vector(ANSWER.to_vec())));
}
#[test]
fn a_catalogue_never_runs_and_a_provider_must_fit() {
    let fixture = Fixture::new();
    let stage = |dir: &Dir, contract| {
        let container = Container::open(&dir.0).unwrap();
        let mut store = Store::new();
        let commit = declare(&mut store, &[], container.model());
        let graph = open(&store, commit);
        let mut provider = Small::new(&[(container.model(), &dir.0)]);
        provider.contract = contract;
        let is_declared = Imported::open(&graph).unwrap().program.is_some();
        (is_declared, Executable::new(&graph, provider).err())
    };
    assert_eq!(stage(&fixture.write(), CONTRACT), (true, None));
    assert_eq!(
        stage(
            &fixture.write_as(|_, graph| without_program(graph)),
            CONTRACT
        ),
        (false, Some(Unfit::Catalogue))
    );
    let other = Some(Unfit::Contract(CONTRACT.into()));
    assert_eq!(stage(&fixture.write(), "f64"), (true, other));

    let mut unknown = Fixture::new();
    unknown.nodes[2]["op"]["op"] = "multiply".into();
    unknown.nodes[1]["op"]["bias"] = true.into();
    let (_, why) = stage(&unknown.write(), CONTRACT);
    let Some(Unfit::Operations(why)) = why else {
        panic!("{why:?}");
    };
    // Every problem is named, not only the first.
    assert_eq!(why.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [3, 4]);
}
#[test]
fn order_repeats_and_identities_survive() {
    let rows = |fixture: &Fixture| {
        let dir = fixture.write();
        let container = Container::open(&dir.0).unwrap();
        let mut store = Store::new();
        let commit = declare(&mut store, &[], container.model());
        let graph = open(&store, commit);
        let read = |id| -> Vec<(Id, Id, String)> {
            let row = graph.row(id).unwrap();
            let uses = row.uses().iter();
            uses.map(|e| (e.id, e.target, e.record.label.to_string()))
                .collect()
        };
        [3, 5].map(read)
    };
    let mut fixture = Fixture::new();
    let [sum, product] = rows(&fixture);
    let targets: Vec<Id> = sum.iter().map(|(_, target, _)| *target).collect();
    assert_eq!(targets, [1, 2, 1]);
    assert_eq!(product[1].1, tensor_id(HEAD, "w"));
    assert_eq!(
        [&*product[0].2, &*product[1].2],
        [role::DEPENDS_ON, role::USES]
    );

    // The order in which the source lists operations means nothing.
    fixture.nodes.as_array_mut().unwrap().reverse();
    assert_eq!(rows(&fixture), [sum.clone(), product.clone()]);
    // A new operation and a new operand leave every other name alone.
    let nodes = fixture.nodes.as_array_mut().unwrap();
    nodes[4]["inputs"] = serde_json::json!([4, 3]);
    nodes.push(serde_json::json!({"id": 9, "inputs": [5], "op": {"op": "add"}}));
    let [same, grown] = rows(&fixture);
    assert_eq!(same, sum);
    assert_eq!([&grown[0], &grown[2]], [&product[0], &product[1]]);
}
