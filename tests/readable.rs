#![cfg(feature = "compute")]
//! What `{:?}` shows of the types that hold a lot.
use knotrail::{
    compute::{Budget, Call, Operations, Options, Session},
    ordered2::{commit, Body, Edit, Graph, Store},
    Pin,
};
use std::sync::Arc;

struct Nothing;
impl Operations for Nothing {
    type Value = ();
    type Error = String;
    fn version(&self) -> Pin {
        [0; 32]
    }
    fn identity(&self, (): &()) -> Pin {
        [0; 32]
    }
    fn run(&self, _: Call<'_, ()>) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn what_holds_a_lot_shows_where_it_stands() {
    let mut store = Store::new();
    let body = Body::new("Step", 1, &[]).unwrap();
    let first = commit(&store, &[], &[Edit::PutNode(1, body)]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let hex: String = first.iter().map(|byte| format!("{byte:02x}")).collect();

    assert!(format!("{store:?}").starts_with("Store { objects: "));
    let graph = Graph::open(&store, first).unwrap();
    assert!(format!("{graph:?}").starts_with(&format!("Graph {{ commit: {hex}, state: ")));
    let mut session = Session::new(Nothing, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, []).unwrap();
    let shown = format!("{session:?}");
    assert!(shown.starts_with(&format!("Session {{ revision: {hex}, ticks: 1, ")));

    let budget = Budget {
        stop: Some(Arc::new(|| false)),
        ..Budget::UNLIMITED
    };
    assert!(format!("{budget:?}").ends_with("can_stop: true }"));
}
