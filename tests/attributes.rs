//! Attributes and ids against plain lists that are searched in full, through
//! undo and nested regions.
use knotrail::{
    attributes::{Attributes, Change, Refers},
    compact::keep,
    identity::{Id, Identities},
    linked::Refused,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Value {
    Number(u8),
    Node(usize),
}
struct Nodes;
impl Refers<Value> for Nodes {
    fn node(value: &Value) -> Option<usize> {
        match value {
            Value::Node(node) => Some(*node),
            Value::Number(_) => None,
        }
    }
    fn set_node(value: &mut Value, node: usize) {
        *value = Value::Node(node);
    }
}
type Held = Attributes<u8, Value, Nodes>;
/// What each node holds, beside what tells it from every other.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plain(Vec<(u64, Vec<(u8, Value)>)>);

struct Random(u64);
impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % most
    }
}
#[track_caller]
fn check(held: &Held, ids: &Identities, plain: &Plain) {
    assert_eq!((held.len(), ids.len()), (plain.0.len(), plain.0.len()));
    for (node, (id, attributes)) in plain.0.iter().enumerate() {
        assert_eq!(held.of(node), attributes);
        assert_eq!(ids.number(Id::from_stored(*id)), Some(node));
        assert_eq!(ids.id(node), Some(Id::from_stored(*id)));
    }
    let mut held_somewhere = 0;
    for attribute in 0..4 {
        let numbers = (0..4).map(Value::Number);
        for value in numbers.chain((0..plain.0.len() + 9).map(Value::Node)) {
            let holds = |n: &usize| plain.0[*n].1.contains(&(attribute, value));
            let expected: Vec<_> = (0..plain.0.len()).filter(holds).collect();
            held_somewhere += expected.len();
            assert!(held.holders(&attribute, &value).eq(expected));
        }
    }
    let all: usize = plain.0.iter().map(|(_, held)| held.len()).sum();
    assert_eq!(held_somewhere, all);
}
/// Change one node at or after `start`, as in an open region.
fn change(
    r: &mut Random,
    start: usize,
    held: &mut Held,
    plain: &mut Plain,
) -> Option<Change<u8, Value>> {
    let node = start + r.below(plain.0.len() - start);
    let attribute = r.below(4) as u8;
    let own = &mut plain.0[node].1;
    let place = own.iter().position(|(a, _)| *a == attribute);
    if r.below(4) == 0 {
        let change = held.clear(node, &attribute);
        let old = place.map(|place| own.remove(place).1);
        assert_eq!(change.as_ref().and_then(|c| c.old().copied()), old);
        return change;
    }
    let value = match r.below(2) {
        0 => Value::Number(r.below(4) as u8),
        _ => Value::Node(r.below(held.len())),
    };
    let change = held.set(node, attribute, value).unwrap();
    assert_eq!(change.old().copied(), place.map(|place| own[place].1));
    match place {
        Some(place) => own[place].1 = value,
        None => own.push((attribute, value)),
    }
    Some(change)
}
fn add(held: &mut Held, ids: &mut Identities, plain: &mut Plain, gone: &[u64]) {
    let id = ids.add().get();
    assert!(!gone.contains(&id) && plain.0.iter().all(|(other, _)| *other != id));
    held.add();
    plain.0.push((id, vec![]));
}

#[test]
fn undo_restores_values_index_and_order_and_never_gives_an_id_again() {
    for seed in 0..60 {
        let (mut r, mut gone) = (Random(seed), vec![]);
        let (mut held, mut ids, mut plain) = (Held::new(), Identities::new(), Plain::default());
        for _ in 0..6 {
            add(&mut held, &mut ids, &mut plain, &gone);
        }
        for _ in 0..10 {
            (0..r.below(8)).for_each(|_| _ = change(&mut r, 0, &mut held, &mut plain));
            check(&held, &ids, &plain);
            let before = (held.clone(), ids.clone(), plain.clone());
            let mut changes = vec![];
            for _ in 0..r.below(3) {
                add(&mut held, &mut ids, &mut plain, &gone);
            }
            for _ in 0..r.below(12) {
                changes.extend(change(&mut r, 0, &mut held, &mut plain));
                check(&held, &ids, &plain);
            }
            changes
                .into_iter()
                .rev()
                .for_each(|change| held.undo(change));
            held.truncate(before.0.len());
            ids.truncate(before.0.len());
            gone.extend(plain.0[before.0.len()..].iter().map(|(id, _)| *id));
            assert!((&held, &ids) == (&before.0, &before.1));
            plain = before.2;
            check(&held, &ids, &plain);
            assert!(gone
                .iter()
                .all(|id| ids.number(Id::from_stored(*id)).is_none()));
        }
    }
}

/// Close the region from `start` in all three.
fn close(
    r: &mut Random,
    start: usize,
    held: &mut Held,
    ids: &mut Identities,
    plain: &mut Plain,
) -> Vec<u64> {
    let wanted: Vec<_> = (start..held.len()).filter(|_| r.below(3) == 0).collect();
    let new = keep(start..held.len(), &wanted, |n, reach| {
        held.reaches(n, reach)
    })
    .unwrap();
    held.close(&new).unwrap();
    ids.close(&new).unwrap();
    let (mut old, mut gone) = (std::mem::take(&mut plain.0), vec![]);
    for (node, (id, mut own)) in old.drain(..).enumerate() {
        if new.get(node).is_none() {
            gone.push(id);
            continue;
        }
        for (_, value) in &mut own {
            if let Value::Node(to) = value {
                *to = new.get(*to).unwrap();
            }
        }
        plain.0.push((id, own));
    }
    gone
}

#[test]
fn nested_regions_keep_what_is_reached_and_ids_follow_their_nodes() {
    let (mut moved, mut released) = (0, 0);
    for seed in 0..200 {
        let (mut r, mut gone) = (Random(seed), vec![]);
        let (mut held, mut ids, mut plain) = (Held::new(), Identities::new(), Plain::default());
        for _ in 0..3 {
            add(&mut held, &mut ids, &mut plain, &gone);
        }
        (0..6).for_each(|_| _ = change(&mut r, 0, &mut held, &mut plain));
        let mut open = vec![];
        for _ in 0..12 {
            if open.is_empty() || r.below(2) == 0 {
                open.push(held.len());
                for _ in 0..1 + r.below(6) {
                    add(&mut held, &mut ids, &mut plain, &gone);
                }
                let start = *open.last().unwrap();
                (0..r.below(16)).for_each(|_| _ = change(&mut r, start, &mut held, &mut plain));
            } else {
                let before = plain.0.clone();
                let start = open.pop().unwrap();
                let now = close(&mut r, start, &mut held, &mut ids, &mut plain);
                released += now.len();
                gone.extend(now);
                let same = before
                    .iter()
                    .zip(&plain.0)
                    .filter(|(a, b)| a.0 == b.0)
                    .count();
                moved += plain.0.len() - same;
            }
            check(&held, &ids, &plain);
            assert!(gone
                .iter()
                .all(|id| ids.number(Id::from_stored(*id)).is_none()));
        }
    }
    assert!(moved > 200 && released > 800, "{moved} {released}");
}

#[test]
fn a_refusal_changes_nothing() {
    let mut held = Held::new();
    assert_eq!(held.set(0, 0, Value::Number(0)), Err(Refused::NoNode(0)));
    (0..4).for_each(|_| _ = held.add());
    assert_eq!(held.set(0, 0, Value::Node(4)), Err(Refused::NoNode(4)));
    assert_eq!(held.clear(0, &0), None);
    held.set(3, 0, Value::Node(2)).unwrap();
    let before = held.clone();
    // Node 3 stays and refers to 2, which would not.
    let new = keep(1..4, &[3], |_, _| ()).unwrap();
    assert_eq!(held.close(&new), Err(Refused::Needed(2)));
    // Numbers for fewer nodes.
    let other = keep(1..3, &[], |_, _| ()).unwrap();
    assert_eq!(held.close(&other), Err(Refused::OtherNodes));
    let mut ids = Identities::new();
    (0..4).for_each(|_| _ = ids.add());
    assert_eq!(ids.close(&other), Err(Refused::OtherNodes));
    assert_eq!(ids.len(), 4);
    assert!(held == before);
    // An older node refers into the region, twice. One reference is enough.
    held.set(0, 0, Value::Node(2)).unwrap();
    held.set(0, 1, Value::Node(2)).unwrap();
    held.clear(0, &0).unwrap();
    let all = keep(1..4, &[1, 2, 3], |_, _| ()).unwrap();
    assert_eq!(held.close(&all), Err(Refused::Held(2)));
    held.clear(0, &1).unwrap();
    assert!(held == before);
    held.close(&all).unwrap();
    assert!(held == before);
}

#[test]
fn nodes_in_use_cannot_be_taken_back() {
    for (from, value) in [(1, Value::Number(1)), (0, Value::Node(1))] {
        let mut held = Held::new();
        (0..2).for_each(|_| _ = held.add());
        held.set(from, 0, value).unwrap();
        let before = held.clone();
        let truncate = std::panic::AssertUnwindSafe(|| held.truncate(1));
        assert!(std::panic::catch_unwind(truncate).is_err());
        assert!(held == before);
    }
}

#[test]
fn stored_ids_are_checked_and_go_on_without_repeats() {
    let mut ids = Identities::new();
    (0..3).for_each(|_| _ = ids.add());
    ids.truncate(1);
    let mut read = Identities::from_stored(ids.as_slice().to_vec(), ids.given()).unwrap();
    assert_eq!((read.add().get(), read.len()), (3, 2));
    let stored = |ids: &[u64], given| {
        let ids = ids.iter().copied().map(Id::from_stored).collect();
        Identities::from_stored(ids, given).is_some()
    };
    assert!(stored(&[], 0) && stored(&[0, 5], 6));
    assert!(!stored(&[0, 5], 5) && !stored(&[5, 5], 9) && !stored(&[5, 1], 9));
}
