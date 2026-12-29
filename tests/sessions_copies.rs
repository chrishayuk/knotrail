#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A session that runs is saved in a repository, and then in a copy of it in which somebody
//! else has saved the same session meanwhile. Neither adds anything to the log, so nothing in
//! it says that these are two histories.
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use desk::{Desk, NAME, ROOMY};
use knotrail::{compute::*, ordered2::*};
use saved::{Bytes, Sums, LIMITS};
use std::sync::Arc;

/// 1 is read by 2 only, and 2 by 3 and by itself a tick later.
fn chain(desk: &mut Desk) {
    let mut edits = vec![];
    for id in 1..=3u64 {
        let edge = |id, target, label| EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        };
        let mut row = vec![];
        if id == 2 {
            row.push(edge(200, 2, "YESTERDAY"));
        }
        if id > 1 {
            row.push(edge(100 + id, id - 1, "READS"));
        }
        edits.push(Edit::PutNode(id, Body::new("Sum", 1, &[]).unwrap()));
        edits.push(Edit::SetRow(id, row));
    }
    let made = commit(&desk.store, &[], &edits).unwrap();
    desk.repo.publish("chain", &made, &[]).unwrap();
    desk.tip = made.admit(&mut desk.store).unwrap();
}
/// Save the session so often in the copy by somebody else, and so often by the one that
/// runs where it was. The two that go on from the copy have to agree.
fn go_on_in_a_copy(others: usize, own: usize) {
    let lazy = Options {
        evaluation: Evaluation::OnDemand,
        ..LIMITS
    };
    let mut desk = Desk::new();
    chain(&mut desk);
    let sessions = desk.sessions(ROOMY);
    let graph = Graph::open(&desk.store, desk.tip).unwrap();
    let mut running = Session::new(Sums, &graph, lazy.clone()).unwrap();
    running.observe(&graph, [(2, 1)]).unwrap();
    running.observe(&graph, []).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut running).unwrap();

    let file = desk.scratch.0.join("copy");
    let mut copy = desk.repo.backup(&file).unwrap();
    let there = Arc::new(Sessions::of(&mut copy, Bytes, ROOMY).unwrap());
    let open = |copy: &Repository| {
        let opened = there.open(copy, NAME, Sums, &desk.store, lazy.clone());
        opened.unwrap().unwrap()
    };
    for _ in 0..others {
        let mut other = open(&copy);
        there.save(&mut copy, NAME, &mut other).unwrap();
    }
    running.demand(&graph, 1, [2]).unwrap();
    for _ in 0..own {
        sessions.save(&mut desk.repo, NAME, &mut running).unwrap();
    }
    running.demand(&graph, 1, [3]).unwrap();
    there.save(&mut copy, NAME, &mut running).unwrap();

    let mut opened = open(&copy);
    let mut said = vec![];
    for session in [&mut opened, &mut running] {
        session.observe(&graph, []).unwrap();
        session.demand(&graph, 2, [3]).unwrap();
        let asked = session.value(2, 3).copied();
        session.settle(&graph).unwrap();
        let all = (1..=3).map(|id| session.value(2, id).copied());
        said.push((asked, all.collect::<Vec<_>>()));
    }
    assert!(said[1].0.is_some());
    assert_eq!(said[0], said[1], "{others} saves there and {own} here");
    Repository::check_sessions(&file).unwrap();
}
#[test]
fn a_save_in_a_copy_is_not_taken_for_ones_own() {
    for (others, own) in [(0, 0), (1, 1), (2, 2), (1, 2), (2, 1)] {
        go_on_in_a_copy(others, own);
    }
}
