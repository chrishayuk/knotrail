//! The incoming index against a plain list of arrivals.
use knotrail::incident::Incoming;

type Kind = u8;
type Source = u8;
const KINDS: Kind = 4;
/// Few enough that equal uses are common.
const SOURCES: Source = 5;

/// What an edit did, so that it can be undone in reverse.
#[derive(Clone, Copy)]
enum Done {
    Appended(Kind, Source),
    Removed(Kind, Source, usize),
    /// Equal uses cannot be told apart by kind and source, so the test keeps
    /// the row itself. See the ordering notes in the architecture guide.
    Retyped,
}
/// A small deterministic generator. Quality does not matter here.
struct Random(u64);
impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % bound
    }
    fn kind(&mut self) -> Kind {
        self.below(KINDS.into()) as Kind
    }
    fn source(&mut self) -> Source {
        self.below(SOURCES.into()) as Source
    }
}
fn agree(row: &Incoming<Kind, Source>, arrivals: &[(Kind, Source)]) {
    assert_eq!(row.is_empty(), arrivals.is_empty());
    for kind in 0..=KINDS {
        let expected = arrivals.iter().filter(|a| a.0 == kind).map(|a| a.1);
        let sources = row.sources(kind);
        assert_eq!(sources.len(), expected.clone().count());
        assert!(sources.eq(expected));
    }
    // A repeated or absent filter never adds a hit, and a miss stays visible.
    for wanted in [
        [None; 3],
        [Some(0), None, Some(2)],
        [Some(1), Some(1), Some(KINDS)],
    ] {
        let is_wanted = |a: &(Kind, Source)| wanted.contains(&Some(a.0));
        let expected: Vec<_> = arrivals
            .iter()
            .map(|a| Some(*a).filter(is_wanted))
            .collect();
        assert_eq!(row.typed_visits(wanted).collect::<Vec<_>>(), expected);
        let sources = expected.iter().map(|hit| hit.map(|(_, source)| source));
        assert!(row.visits(wanted).eq(sources));
        assert_eq!(row.visits(wanted).len(), arrivals.len());
    }
}
fn edit(
    row: &mut Incoming<Kind, Source>,
    arrivals: &mut Vec<(Kind, Source)>,
    random: &mut Random,
) -> Option<Done> {
    let (kind, source) = (random.kind(), random.source());
    let first = arrivals.iter().position(|a| *a == (kind, source));
    match random.below(4) {
        0 | 1 => {
            row.push((kind, source));
            arrivals.push((kind, source));
            Some(Done::Appended(kind, source))
        }
        2 => {
            assert_eq!(row.revise(kind, source, None), first);
            arrivals.remove(first?);
            Some(Done::Removed(kind, source, first?))
        }
        _ => {
            let new = random.kind();
            assert_eq!(row.revise(kind, source, Some(new)), first);
            arrivals[first?].0 = new;
            Some(Done::Retyped)
        }
    }
}

#[test]
fn random_edits_match_a_plain_list_and_undo_exactly() {
    for seed in 0..200 {
        let mut random = Random(seed);
        let (mut row, mut arrivals) = (Incoming::EMPTY, vec![]);
        let mut history = vec![];
        for _ in 0..60 {
            let before = (row.clone(), arrivals.clone());
            match edit(&mut row, &mut arrivals, &mut random) {
                Some(done) => history.push((before, done)),
                None => assert_eq!(row, before.0),
            }
            agree(&row, &arrivals);
        }
        while let Some(((old, list), done)) = history.pop() {
            match done {
                Done::Appended(kind, source) => row.undo_append(kind, source),
                Done::Removed(kind, source, rank) => row.restore(kind, source, rank),
                Done::Retyped => row = old.clone(),
            }
            assert_eq!(row, old);
            agree(&row, &list);
        }
        assert!(row.is_empty() && row == Incoming::default());
    }
}
#[test]
fn a_retyped_use_keeps_its_place_and_a_moved_one_loses_it() {
    let mut row = Incoming::EMPTY;
    for arrival in [(0, 1), (1, 2), (0, 3)] {
        row.push(arrival);
    }
    assert!(row.change(0, 1, Some(1)));
    assert!(row.sources(1).eq([1, 2]));
    assert!(row.change(1, 1, None));
    row.push((1, 1));
    assert!(row.sources(1).eq([2, 1]));
    assert!(!row.change(0, 9, Some(1)));
}
#[test]
#[should_panic]
fn only_the_last_arrival_can_be_undone_as_an_append() {
    let mut row = Incoming::EMPTY;
    row.push((0, 1));
    row.push((1, 2));
    row.undo_append(0, 1);
}
