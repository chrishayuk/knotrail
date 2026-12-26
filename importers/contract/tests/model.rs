//! Models that no format is involved in.
use knotrail::ordered2::{commit, Graph, Store};
use knotrail_import::*;

fn model() -> Model {
    let segment = |name: &str| Segment {
        name: name.into(),
        path: format!("{name}.bin"),
        digest: [7; 32],
        len: 100,
        attributes: Attributes::new(),
    };
    let tensor = |segment, name: &str| Tensor {
        segment,
        name: name.into(),
        element: "I8".into(),
        shape: vec![10],
        offset: 90,
        len: 10,
    };
    let operation = |id, operands: &[u32]| Operation {
        id,
        attributes: Attributes::from([("op".into(), Attribute::Text("sum".into()))]),
        operands: operands.into(),
        tensors: vec![("rates".into(), 1)],
    };
    Model {
        format: "example".into(),
        attributes: Attributes::new(),
        segments: vec![segment("a"), segment("b")],
        tensors: vec![tensor(0, "t"), tensor(1, "t")],
        program: Some(Steps {
            contract: "exact".into(),
            output: 2,
            operations: vec![operation(1, &[]), operation(2, &[1, 1])],
            attributes: Attributes::new(),
        }),
    }
}
#[test]
fn a_graph_does_not_depend_on_the_order_of_reading() {
    let state = |model: &Model| {
        let mut store = Store::new();
        let first = commit(&store, &[], &model.edits().unwrap()).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let program = Imported::open(&graph).unwrap().program.unwrap();
        assert_eq!((program.contract, program.output), ("exact", 2));
        assert_eq!(graph.get(SOURCE).unwrap().id, SOURCE);
        graph.state()
    };
    let one = model();
    let mut other = model();
    other.segments.reverse();
    other
        .tensors
        .iter_mut()
        .for_each(|t| t.segment = 1 - t.segment);
    other.program.as_mut().unwrap().operations.reverse();
    assert_eq!(state(&one), state(&other));
    // Which of two tensors with the same name is used does matter.
    other.program.as_mut().unwrap().operations[0].tensors[0].1 = 0;
    assert_ne!(state(&one), state(&other));
}
#[test]
fn a_model_that_does_not_hold_together_is_refused() {
    type Change = fn(&mut Model);
    fn steps(model: &mut Model) -> &mut Steps {
        model.program.as_mut().unwrap()
    }
    let cases: &[(&str, Change)] = &[
        ("not unique", |m| m.segments[1].name = "a".into()),
        ("not unique", |m| m.tensors[1].segment = 0),
        ("not unique", |m| steps(m).operations[1].id = 1),
        ("cannot be stored", |m| steps(m).operations[0].id = 0),
        ("operation 7 does not exist", |m| steps(m).output = 7),
        ("operation 7 does not exist", |m| {
            steps(m).operations[1].operands[1] = 7
        }),
        ("tensor number 2 does not exist", |m| {
            steps(m).operations[1].tensors[0].1 = 2
        }),
        ("segment number 2 does not exist", |m| {
            m.tensors[0].segment = 2
        }),
        ("outside its segment", |m| m.tensors[0].offset = 91),
        ("outside its segment", |m| m.tensors[0].len = u64::MAX),
        ("cannot be stored", |m| {
            m.attributes.insert("format".into(), Attribute::Bool(true));
        }),
        ("cannot be stored", |m| {
            let nan = Attribute::Float(f64::NAN);
            steps(m).operations[0].attributes.insert("x".into(), nan);
        }),
    ];
    for (expected, change) in cases {
        let mut model = model();
        change(&mut model);
        let refused = model.edits().unwrap_err().to_string();
        assert!(refused.contains(expected), "{expected}: {refused}");
    }
}
#[test]
fn lists_read_back_whole_or_not_at_all() {
    let Attribute::Bytes(bytes) = Attribute::uints(&[1, u64::MAX]) else {
        panic!("lists are bytes");
    };
    assert_eq!(uints(&bytes), Some(vec![1, u64::MAX]));
    assert_eq!(uints(&bytes[1..]), None);
}
