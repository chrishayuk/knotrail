#![cfg(feature = "compute")]
//! What `{:?}` shows of the types that hold a lot.
use knotrail::{
    compute::{Budget, Call, Evolution, Evolve, Operations, Options, Session},
    ordered2::{commit, Body, Edit, Graph, Occurrence, Store},
    pin, Pin,
};
use std::{fmt::Write, sync::Arc};

/// A value that cannot be printed.
struct Secret(u64);
struct Nothing;
impl Operations for Nothing {
    type Value = Secret;
    type Error = String;
    fn version(&self) -> Pin {
        [0; 32]
    }
    fn identity(&self, value: &Secret) -> Pin {
        pin(&value.0.to_le_bytes())
    }
    fn run(&self, call: Call<'_, Secret>) -> Result<Secret, String> {
        Ok(Secret(call.node.id))
    }
}
impl Evolve for Nothing {
    fn is_editor(&self, _: &Occurrence<'_>) -> bool {
        false
    }
    fn edits(&self, _: &Occurrence<'_>, _: &Secret) -> Vec<Edit> {
        vec![]
    }
}
fn hex(pin: Pin) -> String {
    pin.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").unwrap();
        out
    })
}
/// The number behind a name.
fn number(shown: &str, name: &str) -> usize {
    let (_, rest) = shown.split_once(name).unwrap();
    let digits = rest.trim_start_matches([':', ' ']);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap();
    digits[..end].parse().unwrap()
}

#[test]
fn what_holds_a_lot_shows_where_it_stands() {
    let mut store = Store::new();
    // Pins begin with a zero in one of a few versions.
    let (first, bytes) = (1..)
        .find_map(|origin| {
            let body = Body::new("Step", origin, &[]).unwrap();
            let next = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
            let bytes = next.segment().bytes().len();
            (next.pin()[0] < 16).then_some((next, bytes))
        })
        .unwrap();
    let first = first.admit(&mut store).unwrap();
    let hex = hex(first);
    assert!(hex.starts_with('0'));

    let shown = format!("{store:?}");
    assert!(shown.starts_with("Store { objects: "));
    assert_eq!(number(&shown, "bytes"), bytes);
    let graph = Graph::open(&store, first).unwrap();
    assert!(format!("{graph:?}").starts_with(&format!("Graph {{ commit: {hex}, state: ")));
    let mut session = Session::new(Nothing, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, []).unwrap();
    let whole = format!("Session {{ revision: {hex}, ticks: 1, ");
    assert!(format!("{session:?}").starts_with(&whole));
    let evolution = Evolution::new(Nothing, &graph, Options::DEFAULT).unwrap();
    let whole = format!("Evolution(Session {{ revision: {hex}, ticks: 0, ");
    assert!(format!("{evolution:?}").starts_with(&whole));
}
#[test]
fn showing_a_budget_does_not_ask_whether_to_stop() {
    let budget = Budget {
        stop: Some(Arc::new(|| panic!("nobody asked"))),
        ..Budget::UNLIMITED
    };
    assert!(format!("{budget:?}").ends_with("can_stop: true }"));
    assert!(format!("{:?}", Budget::UNLIMITED).ends_with("can_stop: false }"));
}
