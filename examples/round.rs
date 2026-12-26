//! A van's round. Stops are visited in order, parcels and letters are read
//! separately, and a change of plan can be taken back.
//!
//! cargo run --example round
use knotrail::outgoing::{Outgoing, Related};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Load {
    Letter,
    Parcel,
}
use Load::{Letter, Parcel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stop {
    load: Load,
    house: u32,
}
impl Related for Stop {
    type Kind = Load;
    fn kind(&self) -> Load {
        self.load
    }
}
/// House 9 is visited twice with a letter, and both visits count.
const PLANNED: [(Load, u32); 5] = [
    (Letter, 9),
    (Parcel, 4),
    (Letter, 9),
    (Parcel, 7),
    (Letter, 2),
];

fn houses<'a>(stops: impl Iterator<Item = &'a Stop>) -> Vec<u32> {
    stops.map(|stop| stop.house).collect()
}
fn main() {
    let mut round = Outgoing::EMPTY;
    for (load, house) in PLANNED {
        round.push(Stop { load, house });
    }
    println!("letters go to {:?}", houses(round.of(Letter)));
    assert_eq!(houses(round.of(Letter)), [9, 9, 2]);

    // Two stops are done. Every later one is passed, wanted or not.
    let rest: Vec<_> = round.visits([Some(Parcel)], 2).collect();
    let parcels = houses(rest.iter().copied().flatten());
    println!("{} stops to pass, parcels at {parcels:?}", rest.len());
    assert_eq!((rest.len(), parcels), (3, vec![7]));

    let planned = round.clone();
    let mut dropped = vec![];
    round.remove(Letter, |before, stop| dropped.push((before, stop)));
    println!("without letters: {:?}", houses(round.as_slice().iter()));
    assert_eq!(houses(round.as_slice().iter()), [4, 7]);

    round.restore(dropped.into_iter());
    println!("letters are back: {:?}", houses(round.as_slice().iter()));
    assert_eq!(round, planned);
}
