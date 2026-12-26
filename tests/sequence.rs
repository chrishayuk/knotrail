//! Sequences compared with a plain list of groups that finds everything by looking
//! through all of it.
use knotrail::{
    sequence::{Place, Repeated, Sequence},
    undo::{attempt, Edits, Full, Reversal, Work},
};

type Node = usize;
struct Random(u64);
impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % below
    }
}

/// The last group is the open one.
#[derive(Clone, Debug, PartialEq)]
struct Plain(Vec<Vec<Node>>);
impl Plain {
    fn new() -> Self {
        Self(vec![vec![]])
    }
    fn place(&self, member: Node) -> Option<Place> {
        let mut all = self.0.iter().enumerate();
        all.find_map(|(group, members)| {
            let offset = members.iter().position(|m| *m == member)?;
            Some(Place { group, offset })
        })
    }
}
/// Ask everything, also about nodes that are not members.
fn compare(sequence: &Sequence<Node>, plain: &Plain, nodes: usize) {
    let all = plain.0.concat();
    assert_eq!(sequence.as_slice(), all);
    assert_eq!(sequence.len(), all.len());
    assert_eq!(sequence.is_empty(), all.is_empty());
    assert_eq!(sequence.last(), all.last().copied());
    assert_eq!(sequence.cuts(), plain.0.len() - 1);
    assert_eq!(sequence.open(), plain.0.last().unwrap());
    for (group, members) in plain.0.iter().enumerate() {
        assert_eq!(sequence.group(group), Some(&members[..]));
    }
    assert_eq!(sequence.group(plain.0.len()), None);
    assert_eq!(sequence.group(usize::MAX), None);
    for node in 0..nodes {
        let position = all.iter().position(|m| *m == node);
        let before = position.and_then(|at| all[..at].last().copied());
        let after = position.and_then(|at| all.get(at + 1).copied());
        assert_eq!(sequence.position(&node), position);
        assert_eq!(sequence.before(&node), before);
        assert_eq!(sequence.after(&node), after);
        assert_eq!(sequence.place(&node), plain.place(node));
    }
}

#[test]
fn random_edits_and_undoing_them_agree_with_a_plain_list() {
    const NODES: usize = 24;
    let (mut repeated, mut kept) = (0, 0);
    for seed in 0..300 {
        let mut r = Random(seed);
        let (mut sequence, mut plain) = (Sequence::new(), Plain::new());
        // Each state with the member or the cut that led on from it.
        let mut history: Vec<(Sequence<Node>, Plain, Option<Node>)> = vec![];
        for _ in 0..80 {
            let before = (sequence.clone(), plain.clone());
            // Any number can come next, also a smaller one or one taken back.
            match r.next(8) {
                0 | 1 => {
                    sequence.cut();
                    plain.0.push(vec![]);
                    history.push((before.0, before.1, None));
                }
                2 | 3 => match history.pop() {
                    Some((earlier, was, Some(member))) => {
                        // The other way to undo refuses.
                        assert!(!sequence.undo_cut());
                        assert_eq!(sequence, before.0);
                        assert_eq!(sequence.pop(), Some(member));
                        assert_eq!(sequence, earlier);
                        plain = was;
                    }
                    Some((earlier, was, None)) => {
                        assert_eq!(sequence.pop(), None);
                        assert_eq!(sequence, before.0);
                        assert!(sequence.undo_cut());
                        assert_eq!(sequence, earlier);
                        plain = was;
                        kept += usize::from(!earlier.is_empty());
                    }
                    None => {
                        assert_eq!((sequence.pop(), sequence.undo_cut()), (None, false));
                        assert_eq!(sequence, before.0);
                    }
                },
                _ => {
                    let node = r.next(NODES);
                    if plain.place(node).is_some() {
                        assert_eq!(sequence.push(node), Err(Repeated));
                        assert_eq!(sequence, before.0);
                        repeated += 1;
                    } else {
                        assert_eq!(sequence.push(node), Ok(before.0.len()));
                        plain.0.last_mut().unwrap().push(node);
                        history.push((before.0, before.1, Some(node)));
                    }
                }
            }
            compare(&sequence, &plain, NODES + 1);
        }
        while let Some((earlier, was, member)) = history.pop() {
            match member {
                Some(member) => assert_eq!(sequence.pop(), Some(member)),
                None => assert!(sequence.undo_cut()),
            }
            assert_eq!(sequence, earlier);
            compare(&sequence, &was, NODES + 1);
        }
        assert_eq!(sequence, Sequence::default());
    }
    assert!(repeated > 1000 && kept > 1000, "{repeated} {kept}");
}

/// Nodes numbered by position, only some of them in the sequence.
#[derive(Clone, Debug, Default, PartialEq)]
struct Graph {
    nodes: Vec<char>,
    line: Sequence<Node>,
}
enum Undo {
    Push,
    Cut,
}
struct Restoring;
impl Reversal for Restoring {
    type Target = Graph;
    type Undo = Undo;
    type Mark = usize;
    fn mark(g: &Graph) -> usize {
        g.nodes.len()
    }
    fn undo(g: &mut Graph, undo: Undo) -> u64 {
        match undo {
            Undo::Push => assert!(g.line.pop().is_some()),
            Undo::Cut => assert!(g.line.undo_cut()),
        }
        1
    }
    fn reset(g: &mut Graph, nodes: usize) -> u64 {
        let added = g.nodes.len() - nodes;
        g.nodes.truncate(nodes);
        added as u64
    }
}
#[derive(Debug, PartialEq)]
enum Refused {
    Full,
    Repeated,
}
impl From<Full> for Refused {
    fn from(_: Full) -> Self {
        Self::Full
    }
}
impl From<Repeated> for Refused {
    fn from(_: Repeated) -> Self {
        Self::Repeated
    }
}
fn add(edits: &mut Edits<'_, Restoring>, name: char) -> Result<Node, Refused> {
    edits.apply(1, 1, |g| {
        g.nodes.push(name);
        Ok((g.nodes.len() - 1, None))
    })
}
fn append(edits: &mut Edits<'_, Restoring>, node: Node) -> Result<usize, Refused> {
    edits.apply(1, 1, |g| Ok((g.line.push(node)?, Some(Undo::Push))))
}
fn cut(edits: &mut Edits<'_, Restoring>) -> Result<(), Refused> {
    edits.apply(1, 1, |g| {
        g.line.cut();
        Ok(((), Some(Undo::Cut)))
    })
}
/// Nodes 0 to 2 with 1 left out, and a cut at the end.
fn graph() -> Graph {
    let mut graph = Graph {
        nodes: vec!['a', 'x', 'b'],
        line: Sequence::new(),
    };
    graph.line.push(2).unwrap();
    graph.line.push(0).unwrap();
    graph.line.cut();
    graph
}
/// Append against the order of allocation, with cuts between.
fn extend(edits: &mut Edits<'_, Restoring>, names: [char; 3]) -> Result<(), Refused> {
    let [first, other, second] = names;
    let first = add(edits, first)?;
    add(edits, other)?;
    let second = add(edits, second)?;
    append(edits, second)?;
    cut(edits)?;
    cut(edits)?;
    append(edits, first)?;
    Ok(())
}

#[test]
fn every_limit_of_an_attempt_either_suffices_or_changes_nothing() {
    const EDITS: u64 = 7;
    let before = graph();
    for limit in 0..EDITS {
        let (mut g, mut work) = (before.clone(), Work::default());
        let outcome = attempt(&mut g, limit, &mut work, |mut e| {
            extend(&mut e, ['c', 'y', 'd'])
        });
        assert_eq!((outcome, &g), (Err(Refused::Full), &before));
        assert_eq!((work.changes, work.restored), (limit, limit));
        // The numbers that were taken back now go to other nodes.
        let outcome = attempt(&mut g, EDITS, &mut work, |mut e| {
            extend(&mut e, ['z', 'e', 'f'])
        });
        assert_eq!(outcome, Ok(()));
        assert_eq!(g.nodes, ['a', 'x', 'b', 'z', 'e', 'f']);
        let plain = Plain(vec![vec![2, 0], vec![5], vec![], vec![3]]);
        compare(&g.line, &plain, g.nodes.len() + 1);
    }
}

#[test]
fn a_repeated_member_ends_an_attempt_and_restores_everything() {
    let (mut g, mut work) = (graph(), Work::default());
    let outcome = attempt(&mut g, u64::MAX, &mut work, |mut e| {
        extend(&mut e, ['c', 'y', 'd'])?;
        append(&mut e, 2)
    });
    assert_eq!((outcome, g), (Err(Refused::Repeated), graph()));
    assert_eq!((work.changes, work.restored), (7, 7));
}
