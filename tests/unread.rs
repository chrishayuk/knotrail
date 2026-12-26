#![cfg(feature = "compute")]
//! What an operation did not look at cannot change its result.
use knotrail::{
    compute::{Call, Dependence, Given, Limits, Operations, Outcome, Read, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const GIVEN: &str = "Given";
/// Looks at one input, and at one more that the first decides on.
const PICKS: &str = "Picks";
/// Looks at how its first input came about, and at no value.
const TRACES: &str = "Traces";
/// Asks whether its last input was selected, and at nothing else.
const PEEKS: &str = "Peeks";
/// Sums a prefix of its inputs until it meets a zero.
const SCANS: &str = "Scans";
const KINDS: [&str; 5] = [GIVEN, PICKS, TRACES, PEEKS, SCANS];
const PLAIN: &str = "READS";
/// Read only if the first input is odd.
const MAYBE: &str = "MAYBE";
/// Reads the tick before.
const LATE: &str = "LATE";
const USES: [&str; 3] = [PLAIN, MAYBE, LATE];

const LIMITS: Limits = Limits {
    operations: 1 << 20,
    workers: 1,
    remembered: 0,
};

#[derive(Default)]
struct Curious {
    ran: AtomicUsize,
    /// Which uses depend on a value alone, by the low bits of their ID.
    values: u64,
}
fn number(input: Option<Read<'_, u64>>) -> u64 {
    match input {
        Some(Read::Value(n)) => *n,
        Some(Read::Blocked) => 5,
        Some(Read::BeforeStart) => 3,
        Some(Read::Pending) | None => 0,
    }
}
impl Operations for Curious {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"curious")
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == MAYBE
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let first = number(call.inputs.first().map(|i| i.read()));
        let maybe = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(maybe
            .map(|i| i.edge.id)
            .filter(|_| first % 2 == 1)
            .collect())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == LATE)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match self.values >> (edge.id % 64) & 1 {
            0 => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn cost(&self, call: &Call<'_, u64>) -> u64 {
        call.inputs.len() as u64
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        self.ran.fetch_add(1, Relaxed);
        let slot = |slot: usize| number(call.inputs.get(slot).map(|i| i.read()));
        let extra = call.observed.copied().unwrap_or(0);
        Ok(extra
            + match call.node.record.label {
                PICKS => slot(1 + slot(0) as usize % 3) % 7,
                TRACES => {
                    let history = call.inputs.first().and_then(|i| i.history());
                    history.map_or(1, |pin| u64::from(pin[0] % 8))
                }
                PEEKS => match call.inputs.last().map(|i| i.read()) {
                    Some(Read::Blocked) => 1,
                    _ => 2,
                },
                SCANS => {
                    let each = (0..call.inputs.len()).map(slot);
                    each.take_while(|n| n % 4 != 0).sum::<u64>() % 9
                }
                _ => 0,
            })
    }
}
struct Random(u64);
impl Random {
    fn next(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % most
    }
}
const NODES: u64 = 12;
fn row(random: &mut Random, owner: Id, next: &mut Id) -> Edit {
    let uses = (0..random.next(5)).map(|slot| {
        let label = USES[random.next(3) as usize];
        let target = match label {
            LATE => 1 + random.next(NODES),
            _ => 1 + random.next(owner),
        };
        // The first use decides on others, so it is never a candidate.
        let label = if slot == 0 && label == MAYBE {
            PLAIN
        } else {
            label
        };
        *next += 1;
        EdgeDecl {
            id: *next,
            target: if label != LATE && target >= owner {
                1
            } else {
                target
            },
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        }
    });
    let uses = if owner == 1 { vec![] } else { uses.collect() };
    Edit::SetRow(owner, uses)
}
/// Compare with a session that never held anything, and look at every basis.
fn compare(session: &Session<Curious>, graph: &Graph<'_>, seen: &[Vec<(Id, u64)>]) -> usize {
    let values = session.operations().values;
    let ops = Curious {
        values,
        ..Curious::default()
    };
    let mut cold = Session::new(ops, graph, LIMITS).unwrap();
    for values in seen {
        cold.observe(graph, values.iter().copied()).unwrap();
    }
    let mut unread = 0;
    for tick in 0..session.ticks() {
        for node in 1..=NODES {
            assert_eq!(session.value(tick, node), cold.value(tick, node));
            assert_eq!(session.cause(tick, node), cold.cause(tick, node));
            assert_eq!(session.provenance(tick, node), cold.provenance(tick, node));
            let basis = session.basis(graph, tick, node).unwrap().unwrap();
            assert_eq!(
                Some(&basis),
                cold.basis(graph, tick, node).unwrap().as_ref()
            );
            assert_eq!(basis.uses.len(), graph.row(node).unwrap().uses().len());
            for used in &basis.uses {
                unread += usize::from(used.is_unread);
                if let Given::Value(_) = used.given {
                    assert!(session.value(used.tick.unwrap(), used.node).is_some());
                }
            }
        }
    }
    unread
}
#[test]
fn a_result_kept_because_nothing_it_saw_changed_equals_a_new_one() {
    let (mut unread, mut kept) = (0, 0);
    for seed in 1..=300u64 {
        let random = &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut store = Store::new();
        let mut next = 100;
        let mut edits = vec![];
        for id in 1..=NODES {
            let kind = KINDS[random.next(KINDS.len() as u64) as usize];
            edits.push(Edit::PutNode(id, Body::new(kind, 1, &[]).unwrap()));
        }
        for id in 1..=NODES {
            edits.push(row(random, id, &mut next));
        }
        let mut tip = commit(&store, &[], &edits)
            .unwrap()
            .admit(&mut store)
            .unwrap();
        let ops = Curious {
            values: random.next(u64::MAX) & random.next(u64::MAX),
            ..Curious::default()
        };
        let mut session = Session::new(ops, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
        let mut seen: Vec<Vec<(Id, u64)>> = vec![];
        for _ in 0..14 {
            let before = session.operations().ran.load(Relaxed);
            let trace = match random.next(5) {
                0 | 1 => {
                    let values = (1..=NODES).filter(|_| random.next(3) == 0);
                    let mut given: Vec<_> = values.map(|id| (id, 0)).collect();
                    given.iter_mut().for_each(|(_, v)| *v = random.next(6));
                    given.push((1, random.next(6)));
                    given.sort_unstable();
                    given.dedup_by_key(|(id, _)| *id);
                    seen.push(given.clone());
                    session.observe(&Graph::open(&store, tip).unwrap(), given)
                }
                _ => {
                    let owner = 2 + random.next(NODES - 1);
                    let edit = match random.next(3) {
                        0 => {
                            let kind = KINDS[random.next(KINDS.len() as u64) as usize];
                            Edit::PutNode(owner, Body::new(kind, 1, &[]).unwrap())
                        }
                        _ => row(random, owner, &mut next),
                    };
                    let new = commit(&store, &[tip], &[edit]).unwrap();
                    tip = new.admit(&mut store).unwrap();
                    session.revise(&Graph::open(&store, tip).unwrap())
                }
            }
            .unwrap();
            let ran = session.operations().ran.load(Relaxed) - before;
            assert_eq!(ran, trace.ran());
            let is_kept = |(_, _, o): &(u64, Id, Outcome)| matches!(o, Outcome::Unread(_));
            kept += trace.events().filter(is_kept).count();
            unread += compare(&session, &Graph::open(&store, tip).unwrap(), &seen);
        }
    }
    assert!(unread > 10_000 && kept > 2_000, "{unread} {kept}");
}
/// Three sources, a choice between the last two, and a reader of the choice.
fn choice(depends: u64) -> (Store<'static>, Pin, Curious) {
    let mut store = Store::new();
    let mut edits = vec![];
    for (id, kind) in [(1, GIVEN), (2, GIVEN), (3, GIVEN), (4, PICKS), (5, SCANS)] {
        edits.push(Edit::PutNode(id, Body::new(kind, 1, &[]).unwrap()));
    }
    let edge = |id, target| EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(PLAIN, 1, &[]).unwrap(),
    };
    edits.push(Edit::SetRow(4, vec![edge(10, 1), edge(11, 2), edge(12, 3)]));
    edits.push(Edit::SetRow(5, vec![edge(13, 4)]));
    let tip = commit(&store, &[], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let ops = Curious {
        values: depends,
        ..Curious::default()
    };
    (store, tip, ops)
}
#[test]
fn a_reader_of_history_still_runs_and_a_reader_of_the_value_does_not() {
    for (depends, runs) in [(0, 2), (1 << 13, 1)] {
        let (store, tip, ops) = choice(depends);
        let graph = Graph::open(&store, tip).unwrap();
        let mut session = Session::new(ops, &graph, LIMITS).unwrap();
        session.observe(&graph, [(1, 0), (2, 6), (3, 5)]).unwrap();
        let basis = session.basis(&graph, 0, 4).unwrap().unwrap();
        let unread: Vec<_> = basis.uses.iter().map(|used| used.is_unread).collect();
        assert_eq!(unread, [false, false, true]);
        let trace = session.intervene(&graph, 0, 3, Some(4)).unwrap();
        assert!(matches!(trace.outcome(0, 4), Outcome::Unread(_)));
        // The source is replaced, the choice is kept.
        assert_eq!(trace.ran(), runs - 1);
        // Now the choice looks at the other one.
        let trace = session.intervene(&graph, 0, 1, Some(1)).unwrap();
        assert!(matches!(trace.outcome(0, 4), Outcome::Ran(_)));
        assert_eq!(session.value(0, 4), Some(&4));
        let basis = session.basis(&graph, 0, 1).unwrap().unwrap();
        assert!(basis.is_replaced && basis.uses.is_empty());
        assert_eq!(session.basis(&graph, 1, 4).unwrap(), None);
    }
}
#[test]
fn printing_an_input_counts_as_looking_at_it() {
    let (store, tip, _) = choice(0);
    let graph = Graph::open(&store, tip).unwrap();
    struct Prints;
    impl Operations for Prints {
        type Value = String;
        type Error = ();
        fn version(&self) -> Pin {
            pin(b"prints")
        }
        fn identity(&self, value: &String) -> Pin {
            pin(value.as_bytes())
        }
        fn run(&self, call: Call<'_, String>) -> Result<String, ()> {
            Ok(match call.observed {
                Some(given) => given.clone(),
                None => format!("{:?}", call.inputs.iter().map(|i| i.read()).last()),
            })
        }
    }
    struct Debugs;
    impl Operations for Debugs {
        type Value = String;
        type Error = ();
        fn version(&self) -> Pin {
            pin(b"debugs")
        }
        fn identity(&self, value: &String) -> Pin {
            pin(value.as_bytes())
        }
        fn run(&self, call: Call<'_, String>) -> Result<String, ()> {
            Ok(match call.observed {
                Some(given) => given.clone(),
                None => format!("{call:?}").matches("Value(").count().to_string(),
            })
        }
    }
    let given = || (1..=3).map(|id| (id, id.to_string()));
    let mut one = Session::new(Prints, &graph, LIMITS).unwrap();
    one.observe(&graph, given()).unwrap();
    let mut all = Session::new(Debugs, &graph, LIMITS).unwrap();
    all.observe(&graph, given()).unwrap();
    let every = |uses: &[knotrail::compute::Used]| uses.iter().all(|used| !used.is_unread);
    assert!(every(&all.basis(&graph, 0, 4).unwrap().unwrap().uses));
    assert!(every(&one.basis(&graph, 0, 4).unwrap().unwrap().uses));
}
/// Reads one of two candidates. The first input says which, and only the
/// selection looks at it.
struct Routes;
impl Operations for Routes {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"routes")
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.id == 11 || edge.id == 12
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let route = call.inputs[0].value().copied().unwrap_or(0);
        Ok(vec![11 + route % 2])
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        if let Some(given) = call.observed {
            return Ok(*given);
        }
        let read = call.inputs.iter().skip(1);
        Ok(read.filter_map(|input| input.value()).sum())
    }
}
#[test]
fn what_a_selection_looked_at_is_part_of_the_basis() {
    let (store, tip, _) = choice(0);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Routes, &graph, LIMITS).unwrap();
    session.observe(&graph, [(1, 0), (2, 20), (3, 30)]).unwrap();
    let basis = session.basis(&graph, 0, 4).unwrap().unwrap();
    let unread: Vec<_> = basis.uses.iter().map(|used| used.is_unread).collect();
    assert_eq!(unread, [false, false, false]);
    // It chooses the same, and the run had not looked.
    let trace = session.intervene(&graph, 0, 1, Some(2)).unwrap();
    assert!(matches!(trace.outcome(0, 4), Outcome::Unread(_)));
    assert_eq!(session.value(0, 4), Some(&20));
    let trace = session.intervene(&graph, 0, 1, Some(1)).unwrap();
    assert!(matches!(trace.outcome(0, 4), Outcome::Ran(_)));
    assert_eq!(session.value(0, 4), Some(&30));
}
#[test]
fn notes_count_towards_what_may_be_remembered() {
    /// Looks at the first of many inputs only.
    struct First;
    impl Operations for First {
        type Value = u64;
        type Error = ();
        fn version(&self) -> Pin {
            pin(b"first")
        }
        fn identity(&self, value: &u64) -> Pin {
            pin(&value.to_le_bytes())
        }
        fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
            let first = call.inputs.first().and_then(|input| input.value());
            Ok(*call.observed.or(first).unwrap_or(&0))
        }
    }
    const INPUTS: u64 = 1000;
    let mut store = Store::new();
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let mut edits: Vec<_> = (1..=INPUTS + 1)
        .map(|id| Edit::PutNode(id, body(GIVEN)))
        .collect();
    let uses = (1..=INPUTS).map(|id| EdgeDecl {
        id,
        target: id,
        port: 0,
        weight: 1.0,
        body: body(PLAIN),
    });
    edits.push(Edit::SetRow(INPUTS + 1, uses.collect()));
    let commit = commit(&store, &[], &edits).unwrap();
    let tip = commit.admit(&mut store).unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    let limits = Limits {
        remembered: 1 << 20,
        ..LIMITS
    };
    let mut session = Session::new(First, &graph, limits).unwrap();
    session.observe(&graph, [(1, 1)]).unwrap();
    let before = session.remembered();
    session.intervene(&graph, 0, 1, Some(2)).unwrap();
    // The source has no inputs. The reader leaves out all but one.
    let values = 2 * std::mem::size_of::<u64>();
    let held = session.remembered() - before - values;
    assert!(
        (INPUTS as usize / 8..INPUTS as usize / 8 + 64).contains(&held),
        "{held}"
    );
}
