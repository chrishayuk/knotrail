//! Both directions of every use against a plain model that keeps two lists.
use knotrail::{
    compact::keep,
    linked::{Change, Link, Linked, Refused},
    outgoing::Related,
    undo::{attempt, Edits, Full, Reversal, Work},
};
use std::ops::Range;

const KINDS: u8 = 3;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wire {
    kind: u8,
    to: usize,
    label: u64,
}
impl Related for Wire {
    type Kind = u8;
    fn kind(&self) -> u8 {
        self.kind
    }
}
impl Link for Wire {
    fn target(&self) -> usize {
        self.to
    }
    fn set_target(&mut self, to: usize) {
        self.to = to;
    }
}
struct Random(u64);
impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
    fn wire(&mut self, nodes: usize) -> Wire {
        Wire {
            kind: self.below(KINDS.into()) as u8,
            to: self.below(nodes),
            label: self.0,
        }
    }
}
/// Uses by owner, and what arrived at each target, both as plain lists.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plain {
    from: Vec<Vec<Wire>>,
    to: Vec<Vec<(u8, usize)>>,
}
impl Plain {
    fn add(&mut self) {
        self.from.push(vec![]);
        self.to.push(vec![]);
    }
    fn link(&mut self, from: usize, new: Wire) {
        self.from[from].push(new);
        self.to[new.to].push((new.kind, from));
    }
    fn place(&self, from: usize, old: Wire) -> usize {
        let mut arrived = self.to[old.to].iter();
        arrived.position(|use_| *use_ == (old.kind, from)).unwrap()
    }
    fn replace(&mut self, from: usize, slot: usize, new: Wire) {
        let old = std::mem::replace(&mut self.from[from][slot], new);
        let place = self.place(from, old);
        if old.to == new.to {
            self.to[old.to][place].0 = new.kind;
        } else {
            self.to[old.to].remove(place);
            self.to[new.to].push((new.kind, from));
        }
    }
    fn unlink(&mut self, from: usize, kind: u8) {
        for old in self.from[from].clone() {
            if old.kind == kind {
                let place = self.place(from, old);
                self.to[old.to].remove(place);
            }
        }
        self.from[from].retain(|wire| wire.kind != kind);
    }
    /// Everything that the region did is taken out, and what stays arrives
    /// again, one owner after the other.
    fn close(&mut self, region: Range<usize>, new: impl Fn(usize) -> Option<usize>) {
        let closed = self.from.split_off(region.start);
        self.to.truncate(region.start);
        let is_older = |use_: &(u8, usize)| use_.1 < region.start;
        self.to.iter_mut().for_each(|to| to.retain(is_older));
        let stays = |(at, _): &(usize, Vec<Wire>)| new(*at).is_some();
        let kept: Vec<_> = region.zip(closed).filter(stays).collect();
        kept.iter().for_each(|_| self.add());
        for (old, wires) in kept {
            for wire in wires {
                let to = new(wire.to).unwrap();
                self.link(new(old).unwrap(), Wire { to, ..wire });
            }
        }
    }
    fn check(&self, linked: &Linked<Wire>) {
        assert_eq!(linked.len(), self.from.len());
        let all = [0, 1, 2].map(Some);
        for (node, (from, to)) in self.from.iter().zip(&self.to).enumerate() {
            let outgoing = linked.outgoing(node).unwrap();
            assert_eq!(outgoing.as_slice(), from);
            let incoming = linked.incoming(node).unwrap();
            assert!(incoming.typed_visits(all).flatten().eq(to.iter().copied()));
            assert_eq!(incoming.typed_visits(all).len(), to.len());
            for kind in 0..KINDS {
                let of = from.iter().filter(|wire| wire.kind == kind);
                assert!(outgoing.of(kind).eq(of));
                let sources = to.iter().filter(|use_| use_.0 == kind);
                assert!(incoming.sources(kind).eq(sources.map(|use_| use_.1)));
            }
        }
    }
}
/// One random change by an owner from `first` on, in both.
fn change(
    random: &mut Random,
    first: usize,
    linked: &mut Linked<Wire>,
    plain: &mut Plain,
) -> Change<Wire> {
    let from = first + random.below(linked.len() - first);
    let new = random.wire(linked.len());
    let slots = plain.from[from].len();
    match random.below(8) {
        0 => {
            let mut gone = plain.from[from].clone();
            gone.retain(|wire| wire.kind == new.kind);
            plain.unlink(from, new.kind);
            let change = linked.unlink(from, new.kind).unwrap();
            assert!(change.old().eq(&gone));
            assert_eq!(change.uses(), slots - plain.from[from].len());
            change
        }
        1..=3 if slots > 0 => {
            let slot = random.below(slots);
            // Often the same target, where the use keeps its place.
            let to = match random.below(2) {
                0 => plain.from[from][slot].to,
                _ => new.to,
            };
            let new = Wire { to, ..new };
            let old = plain.from[from][slot];
            plain.replace(from, slot, new);
            let change = linked.replace(from, slot, new).unwrap();
            assert!(change.old().eq([&old]));
            change
        }
        _ => {
            plain.link(from, new);
            let change = linked.link(from, new).unwrap();
            assert_eq!(change.old().count(), 0);
            change
        }
    }
}
#[test]
fn random_changes_equal_a_plain_model_and_are_taken_back_exactly() {
    let mut random = Random(7);
    for _ in 0..200 {
        let (mut linked, mut plain) = (Linked::default(), Plain::default());
        // Few nodes, so that many uses share both ends.
        for _ in 0..1 + random.below(5) {
            linked.add();
            plain.add();
        }
        let mut before = vec![];
        for _ in 0..60 {
            let state = linked.clone();
            before.push((state, change(&mut random, 0, &mut linked, &mut plain)));
            plain.check(&linked);
        }
        for (state, change) in before.into_iter().rev() {
            let uses = change.uses();
            assert_eq!(linked.undo(change), uses);
            assert_eq!(linked, state);
        }
    }
}
/// Fill regions inside each other, then close them from the innermost out.
fn nest(
    random: &mut Random,
    (depth, oldest): (usize, usize),
    linked: &mut Linked<Wire>,
    plain: &mut Plain,
) {
    let start = linked.len();
    for _ in 0..1 + random.below(5) {
        linked.add();
        plain.add();
    }
    for _ in 0..random.below(25) {
        let _ = change(random, start, linked, plain);
        // What older nodes do meanwhile arrives in between and has to stay.
        // They must not lead into a region.
        if random.below(4) == 0 {
            let (from, new) = (random.below(start), random.wire(oldest));
            plain.link(from, new);
            let _ = linked.link(from, new).unwrap();
        }
    }
    if depth > 0 {
        nest(random, (depth - 1, oldest), linked, plain);
        for _ in 0..random.below(10) {
            let _ = change(random, start, linked, plain);
        }
    }
    let region = start..linked.len();
    let chosen: Vec<_> = region.clone().filter(|_| random.below(3) == 0).collect();
    let new = keep(region.clone(), &chosen, |node, reach| {
        linked.reaches(node, reach)
    });
    let new = new.unwrap();
    linked.close(&new).unwrap();
    plain.close(region, |node| new.get(node));
    plain.check(linked);
}
#[test]
fn nested_regions_close_as_in_a_plain_model() {
    let mut random = Random(11);
    for _ in 0..2_000 {
        let (mut linked, mut plain) = (Linked::default(), Plain::default());
        for _ in 0..1 + random.below(4) {
            linked.add();
            plain.add();
        }
        for _ in 0..random.below(12) {
            let _ = change(&mut random, 0, &mut linked, &mut plain);
        }
        let depth = random.below(4);
        let oldest = linked.len();
        nest(&mut random, (depth, oldest), &mut linked, &mut plain);
    }
}
fn wire(kind: u8, to: usize) -> Wire {
    Wire { kind, to, label: 0 }
}
#[test]
fn a_refusal_changes_nothing() {
    let mut linked = Linked::default();
    while linked.len() < 4 {
        linked.add();
    }
    for (from, to) in [(2, 0), (2, 3), (3, 1)] {
        let _ = linked.link(from, wire(0, to)).unwrap();
    }
    let before = linked.clone();
    let none = |node, _: &mut dyn FnMut(usize)| assert!(node < 4);
    // Keeps 2 without the node that it needs.
    let needs = keep(2..4, &[2], none).unwrap();
    assert_eq!(linked.close(&needs), Err(Refused::Needed(3)));
    // Not up to the last node, and beyond it.
    for range in [1..3, 2..5] {
        let other = keep(range, &[], none).unwrap();
        assert_eq!(linked.close(&other), Err(Refused::OtherNodes));
    }
    // Node 2 lies before the region and leads into it.
    let held = keep(3..4, &[3], none).unwrap();
    assert_eq!(linked.close(&held), Err(Refused::Held(3)));

    let missing = Err(Refused::NoNode(4));
    assert_eq!(linked.link(4, wire(0, 0)), missing);
    assert_eq!(linked.link(0, wire(0, 4)), missing);
    assert_eq!(linked.unlink(4, 0), missing);
    assert_eq!(linked.replace(2, 0, wire(0, 4)), missing);
    let slot = linked.replace(2, 2, wire(0, 0));
    assert_eq!(slot, Err(Refused::NoSlot(2)));
    assert_eq!(linked, before);
}
#[test]
#[should_panic(expected = "a node still has uses")]
fn a_node_in_use_is_not_taken_back() {
    let mut linked = Linked::default();
    let (a, b) = (linked.add(), linked.add());
    let _ = linked.link(a, wire(0, b)).unwrap();
    linked.truncate(1);
}
/// All that an application has to write to take back any list of edits.
struct Restoring;
impl Reversal for Restoring {
    type Target = Linked<Wire>;
    type Undo = Change<Wire>;
    type Mark = usize;
    fn mark(linked: &Linked<Wire>) -> usize {
        linked.len()
    }
    fn undo(linked: &mut Linked<Wire>, change: Change<Wire>) -> u64 {
        linked.undo(change) as u64
    }
    fn reset(linked: &mut Linked<Wire>, nodes: usize) -> u64 {
        let added = linked.len() - nodes;
        linked.truncate(nodes);
        added as u64
    }
}
#[test]
fn a_transaction_is_restored_at_every_limit() {
    let mut start = Linked::default();
    while start.len() < 3 {
        start.add();
    }
    for (from, kind, to) in [(0, 1, 1), (0, 2, 1), (0, 1, 1), (2, 1, 1)] {
        let _ = start.link(from, wire(kind, to)).unwrap();
    }
    let body = |mut edits: Edits<'_, Restoring>| -> Result<(), Full> {
        let new = edits.apply(1, 1, |g| Ok::<_, Full>((g.add(), None)))?;
        type Edit = fn(&mut Linked<Wire>, usize) -> Result<Change<Wire>, Refused>;
        let all: [(u64, Edit); 4] = [
            (1, |g, new| g.link(new, wire(1, 1))),
            (1, |g, new| g.replace(0, 1, wire(1, new))),
            (3, |g, _| g.unlink(0, 1)),
            (1, |g, new| g.link(0, wire(2, new))),
        ];
        for (held, edit) in all {
            edits.apply(held, held, |g| {
                Ok::<_, Full>(((), Some(edit(g, new).unwrap())))
            })?;
        }
        Ok(())
    };
    const ALL: u64 = 7;
    for limit in 0..=ALL {
        let (mut linked, mut work) = (start.clone(), Work::default());
        let outcome = attempt::<Restoring, _, _>(&mut linked, limit, &mut work, body);
        assert_eq!(outcome.is_ok(), limit == ALL);
        assert_eq!(linked == start, limit < ALL);
        assert_eq!(work.restored, if limit < ALL { work.changes } else { 0 });
    }
}
