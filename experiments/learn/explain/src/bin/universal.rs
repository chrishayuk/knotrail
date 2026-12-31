//! Exhaustive input-language check using the exact cold clause and arbitrary bits.
use learn_invent_control::Policy;
use serde_json::{json, Value};
use std::{collections::BTreeSet, io};
#[derive(Eq, PartialEq, Copy, Clone, Ord, PartialOrd, Default, Debug)]
struct State {
    route: usize,
    active: bool,
    mask: usize,
    paid: usize,
    earlier: Option<bool>,
    skip: bool,
}
fn tick(
    mut s: State,
    t: usize,
    b: bool,
    p: &Policy,
    q: &Policy,
    guard: &[i64],
    four: bool,
) -> State {
    let i = s.route;
    let mut probe = false;
    if i < 3 {
        if t == p[i] {
            s.route = i * 2 + 1 + usize::from(b);
            probe = true;
        }
    } else {
        let info = [
            (i - 3) >> 1,
            (i - 3) % 2,
            s.active as usize,
            s.mask & 1,
            s.mask >> 1,
            s.earlier.unwrap_or(false) as usize,
        ];
        let test = guard.iter().zip(info).all(|(&v, x)| v < 0 || v == x as i64);
        if t == p[i] {
            s.skip = !four && p[i] != q[i] && test;
            if !s.skip {
                probe = true;
                s.earlier = Some(b)
            }
        } else if t == q[i] {
            probe = s.skip || (four && test);
        }
    }
    if probe {
        s.active = b;
        s.paid += 1
    } else if s.active {
        s.active = b;
        if b {
            s.mask |= 1 << (t % 2)
        }
    }
    s
}
fn check(p: Policy, q: Policy, guard: &[i64], four: bool) -> Value {
    assert_eq!(p[..3], q[..3]);
    assert!(p.iter().zip(q).all(|(a, b)| *a <= b));
    let mut states = BTreeSet::from([(State::default(), State::default())]);
    let mut transitions = 0;
    for t in 0..64 {
        let mut next = BTreeSet::new();
        for (a, c) in states {
            for bit in [false, true] {
                next.insert((
                    tick(a, t, bit, &p, &p, &[], false),
                    tick(c, t, bit, &p, &q, guard, four),
                ));
                transitions += 1;
            }
        }
        states = next
    }
    let mut lost = false;
    let mut gained = false;
    for (a, c) in &states {
        lost |= a.mask & !c.mask != 0;
        gained |= c.mask & !a.mask != 0;
        assert!(c.paid >= 3 && c.paid <= 3 + usize::from(four) && a.paid == 3);
    }
    json!({"state_pairs":states.len(),"transitions":transitions,"lost_parity":lost,"added_parity":gained})
}
fn main() {
    let guards: Value = serde_json::from_reader(io::stdin()).unwrap();
    let p: Value =
        serde_json::from_str(include_str!("../../../invent-control/original.json")).unwrap();
    let q: Value =
        serde_json::from_str(include_str!("../../../preserve/evidence/report.json")).unwrap();
    let p: Policy = serde_json::from_value(p["policy"].clone()).unwrap();
    let q: Policy = serde_json::from_value(q["beneficial"][0]["q"].clone()).unwrap();
    let mut out = json!({});
    for (name, extend) in [("new", false), ("extra", true)] {
        let clause: Vec<i64> = serde_json::from_value(guards[name]["clause"].clone()).unwrap();
        assert_eq!(clause.len(), 5 + usize::from(extend));
        out[name] = check(p, q, &clause, extend)
    }
    out["direct"] = check(p, q, &[], false);
    assert_eq!(out["direct"]["lost_parity"], true);
    println!("{out}");
}
