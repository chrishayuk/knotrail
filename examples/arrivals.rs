//! Lorries queue at a warehouse. Whoever arrived first is unloaded first, and
//! the order must survive a change of cargo type and a cancelled departure.
//!
//! cargo run --example arrivals
use knotrail::incident::Incoming;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cargo {
    Chilled,
    Dry,
}
use Cargo::{Chilled, Dry};

/// Sorting by lorry would give another order than their arrival.
const ARRIVED: [(Cargo, u32); 4] = [(Dry, 70), (Chilled, 12), (Dry, 31), (Chilled, 70)];

fn main() {
    let mut queue = Incoming::EMPTY;
    for lorry in ARRIVED {
        queue.push(lorry);
    }
    let show = |event: &str, queue: &Incoming<Cargo, u32>| {
        let all: Vec<_> = queue.visits([Some(Chilled), Some(Dry)]).flatten().collect();
        let chilled: Vec<_> = queue.sources(Chilled).collect();
        println!("{event}: {all:?}, chilled {chilled:?}");
        (all, chilled)
    };
    let before = show("arrived", &queue);
    assert_eq!(before, (vec![70, 12, 31, 70], vec![12, 70]));

    // Lorry 31 is relabelled. It keeps its place between 12 and 70.
    queue.change(Dry, 31, Some(Chilled));
    let relabelled = show("31 is chilled after all", &queue);
    assert_eq!(relabelled, (vec![70, 12, 31, 70], vec![12, 31, 70]));

    let place = queue.revise(Chilled, 12, None).expect("12 is in the queue");
    show("12 leaves", &queue);
    queue.restore(Chilled, 12, place);
    assert_eq!(show("12 never left", &queue), relabelled);
}
