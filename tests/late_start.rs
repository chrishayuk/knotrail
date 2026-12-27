#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a panel accepts from the first tick can serve other values when an
//! evolution takes it up later. **This shows a hazard and not a promise.** Whoever
//! closes it has to change these tests.
use knotrail::{
    compute::{Call, Evolution, Evolve, Operations, Options, Refusal as Refused},
    ordered2::*,
    pin,
    substitution::*,
    Id, Pin,
};
use std::collections::BTreeSet;

const GIVEN: Id = 1;
/// Adds what is given to its own result of the tick before.
const TOTAL: Id = 2;
const READER: Id = 3;
/// Takes the replacement up from the tick after one at which it is told to.
const TAKES_UP: Id = 4;
/// The same total under an ID of its own.
const MOVED: Id = 5;
const READ: Id = 12;
const BEFORE: &str = "Before";
const NOW: &str = "Now";
/// The first tick that runs on the replacement.
const FROM: u64 = 3;
const TICKS: u64 = 6;

fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
}
fn wire(id: Id, target: Id, role: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(role, 1, &[]).unwrap(),
    }
}
fn total(id: Id, first_use: Id) -> [Edit; 2] {
    let uses = [(first_use, GIVEN, NOW), (first_use + 1, id, BEFORE)];
    let uses = uses.map(|(id, target, role)| wire(id, target, role));
    [node(id, "Sum"), Edit::SetRow(id, uses.into())]
}
/// The running sum, moved to another ID.
fn moved() -> Vec<Edit> {
    let mut edits = Vec::from(total(MOVED, 20));
    edits.extend([
        Edit::ReplaceEdge(wire(READ, MOVED, NOW)),
        Edit::SetRow(TOTAL, vec![]),
        Edit::RemoveNode(TOTAL),
    ]);
    edits
}
struct Sums;
impl Operations for Sums {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/late start/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let read: i64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        Ok(read + call.observed.copied().unwrap_or(0))
    }
}
impl Evolve for Sums {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == TAKES_UP
    }
    fn edits(&self, _: &Occurrence<'_>, is_told: &i64) -> Vec<Edit> {
        if *is_told == 1 {
            moved()
        } else {
            vec![]
        }
    }
}
/// One is given at every tick.
fn panel() -> Panel<Sums, fn() -> Sums> {
    Panel {
        operations: || Sums,
        options: Options::DEFAULT,
        observations: vec![vec![(GIVEN, 1)]; TICKS as usize],
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed: TICKS,
    }
}
fn stored(store: &mut Store<'_>) -> Pin {
    let mut edits = vec![node(GIVEN, "Sum"), node(READER, "Sum")];
    edits.push(node(TAKES_UP, "Sum"));
    edits.extend(total(TOTAL, 10));
    edits.push(Edit::SetRow(READER, vec![wire(READ, TOTAL, NOW)]));
    let first = commit(store, &[], &edits).unwrap();
    first.admit(store).unwrap()
}
/// What the reader gives at every tick, if the replacement is taken up or not.
fn served(store: &mut Store<'_>, root: Pin, is_taken_up: bool) -> (Vec<i64>, Evolution<Sums>) {
    let base = Graph::open(store, root).unwrap();
    let mut evolution = Evolution::new(Sums, &base, Options::DEFAULT).unwrap();
    for tick in 0..TICKS {
        let is_told = is_taken_up && tick + 1 == FROM;
        let values = [(GIVEN, 1), (TAKES_UP, is_told.into())];
        evolution.observe(store, values).unwrap();
    }
    let session = evolution.session();
    let values = (0..TICKS).map(|tick| *session.value(tick, READER).unwrap());
    (values.collect(), evolution)
}
/// The same panel, for a replacement that is said to run from a later tick. It
/// does not run it that way, so it shows only what is named and compared.
struct From(Panel<Sums, fn() -> Sums>, u64);
impl Contract for From {
    type Evidence = Behaviour;
    type Error = Refused<()>;
    fn version(&self) -> Pin {
        pin(&[&self.0.version()[..], &self.1.to_le_bytes()].concat())
    }
    fn span(&self) -> Span {
        Span {
            from: self.1,
            judged: self.1..TICKS,
        }
    }
    fn observe(&self, graph: &Graph<'_>, part: &Part) -> Result<Behaviour, Refused<()>> {
        self.0.observe(graph, part)
    }
    fn judge(&self, original: &Behaviour, candidate: &Behaviour) -> Verdict {
        self.0.judge(original, candidate)
    }
    fn encode(&self, evidence: &Behaviour) -> Vec<u8> {
        self.0.encode(evidence)
    }
}
#[test]
fn evidence_for_one_first_tick_is_refused_for_another() {
    let mut store = Store::new();
    let root = stored(&mut store);
    let region = [TOTAL].into();
    let edits = moved();
    let proposal = Proposal {
        original: root,
        region: &region,
        edits: &edits,
    };
    let start = trial(&mut store, proposal, &panel()).unwrap().receipt;
    let whole = 0..TICKS;
    assert_eq!(
        start.span,
        Some(Span {
            from: 0,
            judged: whole
        })
    );
    let late = trial(&mut store, proposal, &From(panel(), FROM));
    let late = late.unwrap().receipt;
    // What is stored says so too, and each number of it counts.
    let bytes = late.encode().unwrap();
    let kept = Receipt::decode(&bytes).unwrap();
    assert_eq!(kept, late);
    for span in [
        Span {
            from: FROM + 1,
            judged: FROM..TICKS,
        },
        Span {
            from: FROM,
            judged: 0..TICKS,
        },
        Span {
            from: FROM,
            judged: FROM..TICKS + 1,
        },
    ] {
        let other = Receipt {
            span: Some(span),
            ..late.clone()
        };
        assert_ne!(other.encode().unwrap(), bytes);
    }

    let other = |receipt: &Receipt, contract| {
        let commit = receipt.candidate;
        let contract = From(panel(), contract);
        let mut store = Store::new();
        stored(&mut store);
        // Refused before anything is built or run: this store lacks the candidate.
        let again = requalify(&mut store, receipt, &contract).unwrap_err();
        let later = requalify_at(&mut store, receipt, commit, 100, &contract).unwrap_err();
        [again, later].map(|refused| match refused {
            Refusal::OtherStart { receipt, contract } => (receipt, contract),
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(other(&start, FROM), [(0, FROM); 2]);
    assert_eq!(other(&kept, 0), [(FROM, 0); 2]);
    // One from before v0.9 counts as from the start.
    let older = Receipt {
        causes: 1,
        span: None,
        ..start
    };
    assert_eq!(other(&older, FROM), [(0, FROM); 2]);
    assert!(requalify(&mut store, &older, &panel()).is_ok());
    let same = requalify(&mut store, &kept, &From(panel(), FROM)).unwrap();
    assert_eq!(same.is_reproduced, Some(true));
}
#[test]
fn what_is_accepted_from_the_first_tick_serves_other_values_when_taken_up_later() {
    let mut store = Store::new();
    let root = stored(&mut store);
    let region = [TOTAL].into();
    let edits = moved();
    let proposal = Proposal {
        original: root,
        region: &region,
        edits: &edits,
    };
    let done = trial(&mut store, proposal, &panel()).unwrap();
    assert_eq!(*done.verdict(), Verdict::Accepted);

    let (right, _) = served(&mut store, root, false);
    assert_eq!(right, [1, 2, 3, 4, 5, 6]);
    // The new sum has no result of the tick before, so it begins again.
    let (late, mut evolution) = served(&mut store, root, true);
    assert_eq!(late, [1, 2, 3, 1, 2, 3]);

    // It is the very commit that was accepted, and nothing notices.
    let session = evolution.session();
    let taken_up = session.revision_at(FROM).unwrap();
    assert_eq!(session.revision_at(FROM - 1), Some(root));
    assert_eq!(taken_up, done.receipt.candidate);
    assert_eq!(evolution.check(&store, 0..TICKS).unwrap(), []);
    let again = requalify(&mut store, &done.receipt, &panel()).unwrap();
    assert_eq!(again.is_reproduced, Some(true));
}
/// The bytes with another span and a digest that fits.
fn with_span(bytes: &[u8], old: &Span, new: &Span) -> Vec<u8> {
    let stored = |span: &Span| {
        let numbers = [span.from, span.judged.start, span.judged.end];
        numbers.map(u64::to_le_bytes).concat()
    };
    let (old, mut bytes) = (stored(old), bytes[..bytes.len() - 32].to_vec());
    let found = bytes.windows(old.len()).position(|part| part == old);
    let at = found.unwrap();
    bytes.splice(at..at + old.len(), stored(new));
    bytes.extend(pin(&bytes));
    bytes
}
#[test]
fn a_span_that_cannot_be_is_neither_written_nor_read() {
    let mut store = Store::new();
    let (root, edits) = (stored(&mut store), moved());
    let proposal = Proposal {
        original: root,
        region: &[TOTAL].into(),
        edits: &edits,
    };
    let receipt = trial(&mut store, proposal, &panel()).unwrap().receipt;
    let asked = requalify_at(&mut store, &receipt, receipt.candidate, 100, &panel());
    let check = asked.unwrap().check;
    let old = receipt.span.clone().unwrap();
    let bytes = [receipt.encode().unwrap(), check.encode().unwrap()];
    for (from, start, end, is_possible) in [
        (0, 0, 0, true),
        (3, 3, 6, true),
        (5, 0, 6, true),
        (3, 3, 3, true),
        (0, 5, 2, false),
        (6, 0, 6, false),
        (7, 0, 6, false),
        (4, 3, 3, false),
        (u64::MAX, 0, 6, false),
    ] {
        let span = Span {
            from,
            judged: start..end,
        };
        let said = format!("{span:?}");
        let (mut receipt, mut check) = (receipt.clone(), check.clone());
        receipt.span = Some(span.clone());
        check.span = Some(span.clone());
        let other = [0, 1].map(|n| with_span(&bytes[n], &old, &span));
        if is_possible {
            assert_eq!(Receipt::decode(&other[0]).unwrap(), receipt, "{said}");
            assert_eq!(Check::decode(&other[1]).unwrap(), check, "{said}");
            assert_eq!([receipt.encode().unwrap(), check.encode().unwrap()], other);
            continue;
        }
        assert!(
            matches!(Receipt::decode(&other[0]), Err(knotrail::Error::Invalid)),
            "{said}"
        );
        assert!(
            matches!(Check::decode(&other[1]), Err(knotrail::Error::Invalid)),
            "{said}"
        );
        assert!(
            matches!(receipt.encode(), Err(knotrail::Error::Invalid)),
            "{said}"
        );
        assert!(
            matches!(check.encode(), Err(knotrail::Error::Invalid)),
            "{said}"
        );
    }
}
