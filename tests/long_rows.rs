//! Edits in rows with many uses. A use that stays as it is and where it is takes no part in
//! an edit, so each result here is compared with the same graph built from nothing.
#![cfg(feature = "ordered2")]
use knotrail::{ordered2::*, Error, Id, Pin};

const OWNER: Id = 1;
const OTHER: Id = 2;
/// Several uses of the row have the same target.
const TARGETS: [Id; 3] = [10, 11, 12];
/// Enough for a tree of several levels.
const LONG: usize = 5_000;
const OF_OTHER: Id = 1_000_000;
const NEW: Id = 2_000_000;
const LIMIT: usize = 1_000;

fn body(label: &str) -> Body {
    Body::new(label, 1, &[]).unwrap()
}
fn edge(id: Id, target: Id) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: body("uses"),
    }
}
fn row(length: usize) -> Vec<EdgeDecl> {
    let targets = TARGETS.iter().cycle();
    (100..)
        .zip(targets)
        .take(length)
        .map(|(id, target)| edge(id, *target))
        .collect()
}
fn build(store: &mut Store<'_>, long: &[EdgeDecl], other: &[EdgeDecl]) -> Pin {
    let ids = [OWNER, OTHER].into_iter().chain(TARGETS);
    let mut edits: Vec<_> = ids.map(|id| Edit::PutNode(id, body("node"))).collect();
    edits.push(Edit::SetRow(OWNER, long.to_vec()));
    edits.push(Edit::SetRow(OTHER, other.to_vec()));
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
fn hex(pin: Pin) -> String {
    pin[..8].iter().map(|b| format!("{b:02x}")).collect()
}
fn places(length: usize) -> [usize; 3] {
    [0, length / 2, length - 1]
}
/// Whether the edits lead to this row, by content, order, identities and history.
fn leads_to(before: &[EdgeDecl], edits: &[Edit], after: &[EdgeDecl]) -> Pin {
    let other = [edge(OF_OTHER, TARGETS[0])];
    let mut store = Store::new();
    let base = build(&mut store, before, &other);
    let tip = commit(&store, &[base], edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let fresh = build(&mut store, after, &other);
    let [old, new, fresh] = [base, tip, fresh].map(|pin| Graph::open(&store, pin).unwrap());
    let read = |graph: &Graph<'_>| -> Vec<_> {
        let row = graph.row(OWNER).unwrap();
        row.uses().iter().map(Outgoing::declaration).collect()
    };
    assert_eq!(read(&new), after);
    assert_eq!(new.state(), fresh.state());
    // The revision before is as it was.
    assert_eq!(read(&old), before);
    for target in TARGETS {
        assert_eq!(
            new.incoming(target).unwrap(),
            fresh.incoming(target).unwrap()
        );
    }
    audit(&store, tip).unwrap();
    assert_eq!(verify_history(&store, tip, LIMIT).unwrap(), 2);
    tip
}
fn refused(edits: &[Edit]) -> Error {
    let mut store = Store::new();
    let base = build(&mut store, &row(LONG), &[edge(OF_OTHER, TARGETS[0])]);
    commit(&store, &[base], edits).map(|_| ()).unwrap_err()
}

#[test]
fn a_use_is_replaced_at_the_start_in_the_middle_and_at_the_end() {
    for length in [1, 2, 40, LONG] {
        let before = row(length);
        for at in places(length) {
            let (mut weight, mut target) = (before.clone(), before.clone());
            weight[at].weight = 2.5;
            target[at].target = if target[at].target == TARGETS[0] {
                TARGETS[1]
            } else {
                TARGETS[0]
            };
            let mut kind = before.clone();
            (kind[at].port, kind[at].body) = (7, body("other"));
            for after in [weight, target, kind] {
                leads_to(&before, &[Edit::ReplaceEdge(after[at].clone())], &after);
                leads_to(&before, &[Edit::SetRow(OWNER, after.clone())], &after);
            }
        }
    }
}
/// Whatever is stored counts as a change, also if it compares as equal or is not shown.
#[test]
fn the_smallest_change_of_a_use_is_kept() {
    let with = |origin, value| Body::new("uses", origin, &[("p", value)]).unwrap();
    let mut before = row(40);
    for at in places(40) {
        before[at].weight = 0.0;
        before[at].body = with(1, Value::Int(0));
    }
    for at in places(40) {
        let changes: [fn(&mut EdgeDecl, [Body; 5]); 6] = [
            |u, _| u.weight = -0.0,
            |u, [origin, ..]| u.body = origin,
            |u, [_, value, ..]| u.body = value,
            |u, [_, _, kind, ..]| u.body = kind,
            |u, [_, _, _, minus, _]| u.body = minus,
            |u, [.., none]| u.body = none,
        ];
        for change in changes {
            let bodies = [
                with(2, Value::Int(0)),
                with(1, Value::Int(1)),
                with(1, Value::Float(0.0)),
                with(1, Value::Float(-0.0)),
                body("uses"),
            ];
            let mut after = before.clone();
            change(&mut after[at], bodies);
            let edits = [Edit::ReplaceEdge(after[at].clone())];
            let mut store = Store::new();
            let base = build(&mut store, &before, &[]);
            let tip = commit(&store, &[base], &edits).unwrap();
            let tip = tip.admit(&mut store).unwrap();
            let states = [base, tip].map(|pin| Graph::open(&store, pin).unwrap().state());
            assert_ne!(states[0], states[1], "{at}");
            leads_to(&before, &edits, &after);
        }
    }
}
#[test]
fn uses_come_go_and_change_places() {
    for length in [2, 40, LONG] {
        let before = row(length);
        for at in places(length) {
            let mut less = before.clone();
            let gone = less.remove(at);
            leads_to(&before, &[Edit::RemoveEdge(gone.id)], &less);
            for target in TARGETS {
                let mut more = before.clone();
                more.insert(at, edge(NEW, target));
                leads_to(
                    &before,
                    &[Edit::InsertEdge(OWNER, at, edge(NEW, target))],
                    &more,
                );
            }
            // The same use, with its identity, in another place.
            let mut moved = less;
            moved.insert(length - 1 - at, gone.clone());
            let edits = [
                Edit::RemoveEdge(gone.id),
                Edit::InsertEdge(OWNER, length - 1 - at, gone),
            ];
            leads_to(&before, &edits, &moved);
        }
        let mut turned = before.clone();
        turned.reverse();
        leads_to(&before, &[Edit::SetRow(OWNER, turned.clone())], &turned);
        leads_to(&before, &[Edit::SetRow(OWNER, vec![])], &[]);
        // Two uses with the same target change places. Only their identities tell.
        if length > TARGETS.len() {
            let mut swapped = before.clone();
            swapped.swap(0, TARGETS.len());
            leads_to(&before, &[Edit::SetRow(OWNER, swapped.clone())], &swapped);
        }
    }
}
#[test]
fn wrong_changes_are_refused_wherever_they_are() {
    let before = row(LONG);
    let missing = NEW;
    for at in places(LONG) {
        let mut twice = before.clone();
        twice[at].id = before[(at + 1) % LONG].id;
        assert_eq!(refused(&[Edit::SetRow(OWNER, twice)]), Error::Invalid);
        let mut foreign = before.clone();
        foreign[at].id = OF_OTHER;
        assert_eq!(refused(&[Edit::SetRow(OWNER, foreign)]), Error::Invalid);
        let again = Edit::InsertEdge(OWNER, at, before[at].clone());
        assert_eq!(refused(&[again]), Error::Invalid);
        let nowhere = Edit::ReplaceEdge(edge(before[at].id, missing));
        assert_eq!(refused(&[nowhere]), Error::Missing);
    }
    assert_eq!(refused(&[Edit::RemoveEdge(missing)]), Error::Missing);
    let beyond = Edit::InsertEdge(OWNER, LONG + 1, edge(NEW, TARGETS[0]));
    assert_eq!(refused(&[beyond]), Error::Invalid);
    // The uses themselves did not change, but what they need went away.
    let changed = Edit::ReplaceEdge(EdgeDecl {
        weight: 2.0,
        ..before[0].clone()
    });
    assert_eq!(refused(&[Edit::RemoveNode(TARGETS[1])]), Error::Missing);
    assert_eq!(
        refused(&[changed.clone(), Edit::RemoveNode(TARGETS[1])]),
        Error::Missing
    );
    assert_eq!(refused(&[changed, Edit::RemoveNode(OWNER)]), Error::Missing);
}
/// Taken from v0.10.2, which looked up every use of the row.
#[test]
fn the_identities_are_those_of_v0_10_2() {
    let before = row(LONG);
    let pins: Vec<_> = places(LONG)
        .into_iter()
        .map(|at| {
            let mut after = before.clone();
            after[at].weight = 2.5;
            hex(leads_to(
                &before,
                &[Edit::ReplaceEdge(after[at].clone())],
                &after,
            ))
        })
        .collect();
    assert_eq!(
        pins,
        ["ae8becea591d7513", "adc3c43bb0e2bf1c", "9b96e1be30206a5c"]
    );
}
#[test]
fn many_revisions_of_a_long_row_replay() {
    const EDITS: usize = 60;
    let mut expected = row(LONG);
    let mut store = Store::new();
    let mut tip = build(&mut store, &expected, &[]);
    let mut seen = vec![(tip, expected.clone())];
    for n in 0..EDITS {
        let at = n * 997 % expected.len();
        let edit = match n % 4 {
            0 => {
                expected.insert(at, edge(NEW + n as Id, TARGETS[n % 3]));
                Edit::InsertEdge(OWNER, at, expected[at].clone())
            }
            1 => Edit::RemoveEdge(expected.remove(at).id),
            _ => {
                expected[at].weight += n as f64;
                Edit::ReplaceEdge(expected[at].clone())
            }
        };
        tip = commit(&store, &[tip], &[edit])
            .unwrap()
            .admit(&mut store)
            .unwrap();
        seen.push((tip, expected.clone()));
    }
    assert_eq!(verify_history(&store, tip, LIMIT).unwrap(), EDITS + 1);
    for (pin, row) in seen {
        let graph = Graph::open(&store, pin).unwrap();
        let read = graph.row(OWNER).unwrap();
        assert!(read.uses().iter().map(Outgoing::declaration).eq(row));
    }
}
