//! Several structures that must agree, changed together and taken back together.
use knotrail::{
    holders::Holders,
    incident::Incoming,
    outgoing::{Outgoing, Related},
    undo::{attempt, Edits, Full, Reversal, Work},
};
use std::panic::{catch_unwind, AssertUnwindSafe};

type Node = usize;
type Kind = u64;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    kind: Kind,
    to: Node,
}
impl Related for Link {
    type Kind = Kind;
    fn kind(&self) -> Kind {
        self.kind
    }
}
/// A graph that keeps both directions and finds nodes by colour.
#[derive(Clone, Debug, Default, PartialEq)]
struct Network {
    from: Vec<Outgoing<Link>>,
    to: Vec<Incoming<Kind, Node>>,
    colours: Vec<Option<u64>>,
    by_colour: Holders<(), u64, Node>,
}
enum Undo {
    Unlink(Node),
    /// Slot and rank of each link that was removed.
    Relink(Node, Vec<(usize, Link, usize)>),
    Colour(Node, Option<u64>),
}
impl Network {
    fn colour(&mut self, node: Node, new: Option<u64>) -> Option<u64> {
        let old = std::mem::replace(&mut self.colours[node], new);
        if let Some(old) = old {
            self.by_colour.remove(&(), &old, node);
        }
        if let Some(new) = new {
            self.by_colour.insert((), new, node);
        }
        old
    }
}
struct Restoring;
impl Reversal for Restoring {
    type Target = Network;
    type Undo = Undo;
    type Mark = usize;
    fn mark(g: &Network) -> usize {
        g.from.len()
    }
    fn undo(g: &mut Network, undo: Undo) -> u64 {
        match undo {
            Undo::Unlink(from) => {
                let link = g.from[from].pop().unwrap();
                g.to[link.to].undo_append(link.kind, from);
                1
            }
            Undo::Relink(from, removed) => {
                g.from[from].restore(removed.iter().map(|r| (r.0, r.1)));
                for (_, link, rank) in removed.iter().rev() {
                    g.to[link.to].restore(link.kind, from, *rank);
                }
                removed.len() as u64
            }
            Undo::Colour(node, old) => {
                g.colour(node, old);
                1
            }
        }
    }
    fn reset(g: &mut Network, nodes: usize) -> u64 {
        let added = g.from.len() - nodes;
        g.from.truncate(nodes);
        g.to.truncate(nodes);
        g.colours.truncate(nodes);
        added as u64
    }
}
#[derive(Debug, PartialEq)]
enum Refused {
    Full,
    Asked,
}
impl From<Full> for Refused {
    fn from(_: Full) -> Self {
        Self::Full
    }
}
type Outcome = Result<(), Refused>;
fn add(edits: &mut Edits<'_, Restoring>) -> Outcome {
    edits.apply(1, 1, |g| {
        g.from.push(Outgoing::EMPTY);
        g.to.push(Incoming::EMPTY);
        g.colours.push(None);
        Ok(((), None))
    })
}
fn connect(edits: &mut Edits<'_, Restoring>, from: Node, link: Link) -> Outcome {
    edits.apply(1, 1, |g| {
        g.from[from].push(link);
        g.to[link.to].push((link.kind, from));
        Ok(((), Some(Undo::Unlink(from))))
    })
}
fn disconnect(edits: &mut Edits<'_, Restoring>, from: Node, kind: Kind) -> Outcome {
    let count = edits.from[from].slots(kind).len() as u64;
    edits.apply(3 * count, count, |g| {
        let mut links = vec![];
        g.from[from].remove(kind, |slot, link| links.push((slot, link)));
        let to = &mut g.to;
        let unlink = |(slot, link): (usize, Link)| {
            let rank = to[link.to].revise(link.kind, from, None).unwrap();
            (slot, link, rank)
        };
        let removed = links.into_iter().map(unlink).collect();
        Ok(((), Some(Undo::Relink(from, removed))))
    })
}
fn paint(edits: &mut Edits<'_, Restoring>, node: Node, colour: Option<u64>) -> Outcome {
    edits.apply(2, 1, |g| {
        let old = g.colour(node, colour);
        Ok(((), Some(Undo::Colour(node, old))))
    })
}

struct Random(u64);
impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % below
    }
}
/// The same random edits for the same seed, stopping after some of them.
fn edit(edits: &mut Edits<'_, Restoring>, seed: u64, count: usize) -> Outcome {
    let mut r = Random(seed);
    for _ in 0..count {
        let nodes = edits.from.len();
        let (node, kind) = (r.next(nodes.max(1)), r.next(3) as u64);
        match r.next(6) {
            _ if nodes == 0 => add(edits)?,
            0 => add(edits)?,
            1 => disconnect(edits, node, kind)?,
            2 => paint(edits, node, [None, Some(kind)][r.next(2)])?,
            _ => {
                let to = r.next(nodes);
                connect(edits, node, Link { kind, to })?;
            }
        }
    }
    Ok(())
}
const UNLIMITED: u64 = u64::MAX;
const EDITS: usize = 40;
/// A network with some history, so that removals have something to restore.
fn network(seed: u64) -> Network {
    let mut g = Network::default();
    let done = attempt(&mut g, UNLIMITED, &mut Work::default(), |mut e| {
        edit(&mut e, seed, EDITS)
    });
    done.unwrap();
    g
}

#[test]
fn an_error_after_any_edit_restores_everything() {
    for seed in 0..40 {
        let before = network(seed);
        for count in 0..=EDITS {
            let (mut g, mut work) = (before.clone(), Work::default());
            let outcome = attempt(&mut g, UNLIMITED, &mut work, |mut e| {
                edit(&mut e, seed + 1000, count)?;
                Err::<(), _>(Refused::Asked)
            });
            assert_eq!(outcome, Err(Refused::Asked));
            assert_eq!(g, before);
            assert_eq!(work.restored, work.changes);
        }
    }
}

#[test]
fn every_limit_either_suffices_or_changes_nothing() {
    for seed in 0..10 {
        let before = network(seed);
        let run = |limit| {
            let (mut g, mut work) = (before.clone(), Work::default());
            let body = |mut e: Edits<'_, _>| edit(&mut e, seed + 1000, EDITS);
            let outcome = attempt(&mut g, limit, &mut work, body);
            (outcome, g, work)
        };
        let (_, after, full) = run(UNLIMITED);
        assert_eq!((full.peak, full.restored), (full.held, 0));
        for limit in 0..full.held {
            let (outcome, g, work) = run(limit);
            assert_eq!((outcome, &g), (Err(Refused::Full), &before));
            assert!(work.peak <= limit && work.restored == work.changes);
        }
        // Exactly enough, and a refusal before leaves no trace in a retry.
        assert_eq!(run(full.held), (Ok(()), after, full));
    }
}

#[test]
fn a_panic_restores_everything_and_goes_on() {
    let before = network(3);
    let (mut g, mut work) = (before.clone(), Work::default());
    let caught = catch_unwind(AssertUnwindSafe(|| {
        attempt(&mut g, UNLIMITED, &mut work, |mut e| -> Outcome {
            edit(&mut e, 5, EDITS)?;
            panic!("asked to");
        })
    }));
    assert!(caught.is_err());
    assert_eq!(g, before);
    assert!(work.changes > 0 && work.restored == work.changes);
}

#[test]
fn reserved_values_count_against_the_limit_until_replaced() {
    let (mut g, mut work) = (Network::default(), Work::default());
    let outcome = attempt(&mut g, 5, &mut work, |mut e| {
        add(&mut e)?;
        assert_eq!(e.reserve(5), Err(Full));
        e.reserve(4)?;
        assert_eq!((e.free(), add(&mut e)), (0, Err(Refused::Full)));
        e.reserve(1)?;
        assert_eq!((e.free(), e.work().peak), (3, 5));
        add(&mut e)
    });
    assert_eq!((outcome, g.from.len()), (Ok(()), 2));
    let expected = Work {
        changes: 2,
        restored: 0,
        held: 2,
        peak: 5,
    };
    assert_eq!(work, expected);
}
