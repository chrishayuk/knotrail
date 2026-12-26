//! The whole interface of the settled modules, spelled out. If this stops
//! compiling, a promise in docs/adopting.md is about to be broken.
use knotrail::{
    chain::{self, Broken, Links},
    incident::Incoming,
    outgoing::{Outgoing, Related},
    rows::{Rows, WrongWidth},
    undo::{self, Edits, Full, Reversal, Work},
};
use std::{error::Error, fmt::Debug};

fn is_plain<T: Clone + Debug + PartialEq>() {}
fn is_error<T: Copy + Eq + Error>() {}

#[test]
fn uses_in_order_of_arrival() {
    is_plain::<Incoming<u8, u32>>();
    let mut uses: Incoming<u8, u32> = Incoming::default();
    assert!(uses.is_empty() && Incoming::<u8, u32>::EMPTY == uses);
    uses.push((1, 10));
    uses.push((2, 20));
    uses.push((1, 30));
    let changed: bool = uses.change(2, 20, Some(1));
    assert!(changed);
    let sources: Vec<u32> = uses.sources(1).collect();
    let rank: Option<usize> = uses.revise(1, 10, None);
    uses.restore(1, 10, rank.unwrap());
    assert_eq!(uses.sources(1).len(), 3);
    assert!(uses.sources(1).eq(sources));
    let typed: Vec<Option<(u8, u32)>> = uses.typed_visits([Some(1), None]).collect();
    let plain: Vec<Option<u32>> = uses.visits([Some(1), None]).collect();
    assert_eq!((typed.len(), plain.len()), (3, 3));
    uses.push((3, 40));
    uses.undo_append(3, 40);
    assert_eq!(uses.sources(3).len(), 0);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Use(u8, u32);
impl Related for Use {
    type Kind = u8;
    fn kind(&self) -> u8 {
        self.0
    }
}
#[test]
fn outgoing_uses_by_relationship() {
    is_plain::<Outgoing<Use>>();
    let mut uses: Outgoing<Use> = Outgoing::default();
    assert_eq!(uses, Outgoing::EMPTY);
    for each in [Use(1, 1), Use(2, 2), Use(1, 3)] {
        uses.push(each);
    }
    let replaced: Result<Use, Use> = uses.replace(1, Use(1, 4));
    assert_eq!(
        (replaced, uses.replace(9, Use(0, 0))),
        (Ok(Use(2, 2)), Err(Use(0, 0)))
    );
    uses.update(|each| each.1 += 1);
    let slots: Vec<usize> = uses.slots(1).rev().collect();
    let of: Vec<&Use> = uses.of(1).collect();
    let visits: Vec<Option<&Use>> = uses.visits([Some(1), None], 1).collect();
    assert_eq!((slots, of.len(), visits.len()), (vec![2, 1, 0], 3, 2));
    let before: Vec<Use> = uses.as_slice().to_vec();
    let mut removed: Vec<(usize, Use)> = vec![];
    uses.remove(1, |at, each| removed.push((at, each)));
    uses.restore(removed.iter().copied());
    assert_eq!(uses.as_slice(), before);
    let last: Option<Use> = uses.pop();
    assert_eq!(last, Some(Use(1, 4)));
}

/// A list that is only appended to.
struct List;
impl Reversal for List {
    type Target = Vec<u8>;
    type Undo = ();
    type Mark = usize;
    fn mark(target: &Vec<u8>) -> usize {
        target.len()
    }
    fn undo(target: &mut Vec<u8>, (): ()) -> u64 {
        u64::from(target.pop().is_some())
    }
    fn reset(target: &mut Vec<u8>, mark: usize) -> u64 {
        target.truncate(mark);
        0
    }
}
#[test]
fn edits_that_can_be_taken_back() {
    is_error::<Full>();
    is_plain::<Work>();
    let (mut list, mut work) = (vec![7], Work::default());
    let add = |edits: &mut Edits<'_, List>| {
        edits.apply(1, 1, |list| -> Result<_, Full> {
            list.push(8);
            Ok((list.len(), Some(())))
        })
    };
    let refused: Result<(), Full> =
        undo::attempt::<List, _, _>(&mut list, 2, &mut work, |mut e| {
            let length: usize = add(&mut e)?;
            assert_eq!((length, e.len()), (2, 2));
            e.reserve(1)?;
            let seen: (u64, u64, Work) = (e.reserved(), e.free(), e.work());
            assert_eq!((seen.0, seen.1, seen.2.held), (1, 0, 1));
            add(&mut e).map(|_| ())
        });
    assert_eq!((refused, list), (Err(Full), vec![7]));
    let Work {
        changes,
        restored,
        held,
        peak,
    } = work;
    assert_eq!((changes, restored, held, peak), (1, 1, 1, 2));
}

#[test]
fn rows_of_values() {
    is_plain::<Rows<u32, f32>>();
    is_error::<WrongWidth>();
    let mut rows: Rows<u32, f32> = Rows::new(2);
    let is_new: Result<bool, WrongWidth> = rows.set(5, &[1.0, 2.0]);
    assert_eq!((is_new, rows.set(5, &[1.0])), (Ok(true), Err(WrongWidth)));
    rows.set(6, &[3.0, 4.0]).unwrap();
    let position: Option<usize> = rows.position(&6);
    let of: Option<&[f32]> = rows.of(&6);
    assert_eq!((position, of), (Some(1), Some(rows.row(1))));
    assert_eq!((rows.width(), rows.len(), rows.is_empty()), (2, 2, false));
    let owners: &[u32] = rows.owners();
    let values: &[f32] = rows.values();
    assert_eq!((owners.len(), values.len(), rows.iter().len()), (2, 4, 2));
    rows.rename_from(1, |owner| Some(owner + 1));
    let last: Option<u32> = rows.pop();
    assert_eq!(last, Some(7));
}

/// Nodes up to a number, each linked to the next.
struct Line(u32);
impl Links for Line {
    type Node = u32;
    type Error = Broken;
    fn is_inside(&self, node: u32) -> Result<bool, Broken> {
        Ok(node < self.0)
    }
    fn before(&self, node: u32) -> impl Iterator<Item = u32> {
        node.checked_sub(1).into_iter()
    }
    fn after(&self, node: u32) -> impl Iterator<Item = u32> {
        std::iter::once(node + 1)
    }
}
#[test]
fn one_line() {
    is_error::<Broken>();
    let mut seen = vec![];
    let done: Result<(), Broken> = chain::follow(&Line(3), &[2, 0, 1], |node| seen.push(node));
    assert_eq!((done, seen), (Ok(()), vec![0, 1, 2]));
    match chain::follow(&Line(3), &[9], |_| ()).unwrap_err() {
        Broken::Outside => {}
        other @ (Broken::Branch | Broken::Starts | Broken::Incomplete) => panic!("{other}"),
    }
}
