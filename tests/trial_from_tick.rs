#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Replacements that are taken up at a later tick, judged as an evolution would
//! run them. The evolution itself says what is right.
use knotrail::{
    compute::{Call, Evolution, Evolve, Operations, Options},
    ordered2::*,
    pin,
    substitution::*,
    Id, Pin,
};
use std::collections::BTreeSet;

const GIVEN: Id = 1;
const PART: Id = 2;
/// Reads the part twice: now, and as it was a tick before.
const READER: Id = 3;
const TAKES_UP: Id = 4;
/// What only a replacement has.
const NEW: Id = 5;
const OCCURRENCES: u64 = 4;
const READS: [Id; 2] = [12, 13];
const BEFORE: &str = "Before";
const NOW: &str = "Now";
mod cell {
    pub const SUM: &str = "Sum";
    /// Its first input, whatever else it reads.
    pub const FIRST: &str = "First";
}
const FROM: u64 = 20;
const TICKS: u64 = 26;

/// Takes these edits up when it is told to.
struct Sheet(Vec<Edit>);
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/trial from tick/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let mut read = call.inputs.iter().map(|input| input.value());
        let read: i64 = match call.node.record.label {
            cell::FIRST => read.next().flatten().copied().ok_or(())?,
            _ => read.flatten().sum(),
        };
        Ok(read + call.observed.copied().unwrap_or(0))
    }
}
impl Evolve for Sheet {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == TAKES_UP
    }
    fn edits(&self, _: &Occurrence<'_>, is_told: &i64) -> Vec<Edit> {
        match is_told {
            1 => self.0.clone(),
            _ => vec![],
        }
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
}
fn wire(id: Id, (target, role): (Id, &str)) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(role, 1, &[]).unwrap(),
    }
}
fn row(owner: Id, first_use: Id, uses: &[(Id, &str)]) -> Edit {
    let uses = (first_use..).zip(uses).map(|(id, read)| wire(id, *read));
    Edit::SetRow(owner, uses.collect())
}
/// Remove the part and let its reader read the new occurrence.
fn move_reader() -> Vec<Edit> {
    let uses = READS.into_iter().zip([(NEW, NOW), (NEW, BEFORE)]);
    let mut edits: Vec<Edit> = uses
        .map(|(id, read)| Edit::ReplaceEdge(wire(id, read)))
        .collect();
    edits.extend([row(PART, 0, &[]), Edit::RemoveNode(PART)]);
    edits
}
struct Case {
    name: &'static str,
    /// The part as it was: its label and its uses.
    original: (&'static str, &'static [(Id, &'static str)]),
    edits: Vec<Edit>,
    /// Whether it is the same also when it is taken up later.
    is_same_later: bool,
    /// Operations that run from the later tick on, before and after.
    runs: [u64; 2],
}
/// All of them are the same from the start.
fn cases() -> [Case; 4] {
    [
        Case {
            name: "a running sum under a new ID",
            original: (cell::SUM, &[(GIVEN, NOW), (PART, BEFORE)]),
            edits: [
                vec![
                    node(NEW, cell::SUM),
                    row(NEW, 20, &[(GIVEN, NOW), (NEW, BEFORE)]),
                ],
                move_reader(),
            ]
            .concat(),
            is_same_later: false,
            runs: [12, 12],
        },
        Case {
            name: "no state, but it reads a new occurrence of the tick before",
            original: (cell::SUM, &[(GIVEN, BEFORE)]),
            edits: vec![
                node(NEW, cell::SUM),
                row(NEW, 20, &[(GIVEN, NOW)]),
                row(PART, 30, &[(NEW, BEFORE)]),
            ],
            is_same_later: false,
            runs: [0, 18],
        },
        Case {
            name: "no state under a new ID, with a reader one tick late",
            original: (cell::SUM, &[(GIVEN, NOW)]),
            edits: [
                vec![node(NEW, cell::SUM), row(NEW, 20, &[(GIVEN, NOW)])],
                move_reader(),
            ]
            .concat(),
            is_same_later: false,
            runs: [0, 12],
        },
        Case {
            name: "a state that does not matter, replaced by none",
            original: (cell::FIRST, &[(GIVEN, NOW), (PART, BEFORE)]),
            edits: vec![node(PART, cell::SUM), row(PART, 30, &[(GIVEN, NOW)])],
            is_same_later: true,
            runs: [12, 12],
        },
    ]
}
fn given(tick: u64) -> i64 {
    (tick * 5 % 7 + 1) as i64
}
fn panel(from: u64, scope: Scope) -> Panel<Sheet, fn() -> Sheet> {
    Panel {
        operations: || Sheet(vec![]),
        options: Options::DEFAULT,
        observations: (0..TICKS).map(|t| vec![(GIVEN, given(t))]).collect(),
        from,
        scope,
        watched: BTreeSet::new(),
        needed: 3,
    }
}
impl Case {
    fn stored(&self, store: &mut Store<'_>) -> Pin {
        let first = commit(store, &[], &self.first()).unwrap();
        first.admit(store).unwrap()
    }
    fn first(&self) -> Vec<Edit> {
        let (label, uses) = self.original;
        vec![
            node(GIVEN, cell::SUM),
            node(PART, label),
            node(READER, cell::SUM),
            node(TAKES_UP, cell::SUM),
            row(PART, 10, uses),
            row(READER, READS[0], &[(PART, NOW), (PART, BEFORE)]),
        ]
    }
    fn tried(&self, store: &mut Store<'_>, root: Pin, contract: &impl Tries) -> Verdict {
        let proposal = Proposal {
            original: root,
            region: &[PART].into(),
            edits: &self.edits,
        };
        contract.tried(store, proposal)
    }
    /// What the reader gives in an evolution that takes the replacement up at a
    /// tick, or never.
    fn served(&self, store: &mut Store<'_>, root: Pin, from: Option<u64>) -> Vec<i64> {
        let base = Graph::open(store, root).unwrap();
        let ops = Sheet(self.edits.clone());
        let mut evolution = Evolution::new(ops, &base, Options::DEFAULT).unwrap();
        for tick in 0..TICKS {
            let is_told = from == Some(tick + 1);
            let values = [(GIVEN, given(tick)), (TAKES_UP, is_told.into())];
            evolution.observe(store, values).unwrap();
        }
        let session = evolution.session();
        let value = |tick| *session.value(tick, READER).unwrap();
        (0..TICKS).map(value).collect()
    }
}
trait Tries {
    fn tried(&self, store: &mut Store<'_>, proposal: Proposal<'_>) -> Verdict;
}
impl<C: Contract<Error: std::fmt::Debug>> Tries for C {
    fn tried(&self, store: &mut Store<'_>, proposal: Proposal<'_>) -> Verdict {
        let done = trial(store, proposal, self).unwrap();
        done.verdict().clone()
    }
}
fn read(seen: &Behaviour, tick: u64) -> Option<Pin> {
    seen.0[tick as usize].get(&Point::Occurrence(READER))?.value
}
#[test]
fn what_holds_from_the_start_can_fail_from_a_later_tick() {
    for case in cases() {
        let mut store = Store::new();
        let root = case.stored(&mut store);
        for scope in [Scope::Graph, Scope::Readers] {
            let start = case.tried(&mut store, root, &panel(0, scope));
            assert_eq!(start, Verdict::Accepted, "{} {scope:?}", case.name);
            let later = case.tried(&mut store, root, &panel(FROM, scope));
            let expected = match case.is_same_later {
                true => Verdict::Accepted,
                false => Verdict::Rejected,
            };
            assert_eq!(later, expected, "{} {scope:?}", case.name);
            // Whoever allows no difference is as strict with a tolerance.
            let strict = Tolerant {
                panel: panel(FROM, scope),
                terms: Terms {
                    name: "none".into(),
                    version: 1,
                },
                agree: |a: &i64, b: &i64| Agreement {
                    is_within: a == b,
                    difference: None,
                },
            };
            assert_eq!(strict.span().from, FROM);
            let strict = case.tried(&mut store, root, &strict);
            assert_eq!(strict == Verdict::Rejected, !case.is_same_later);
        }
    }
}
/// At every first tick the panel sees what the evolution serves, and its verdict
/// is what comparing the two evolutions says.
#[test]
fn a_panel_sees_what_an_evolution_serves() {
    let mut rejected = 0;
    for case in cases() {
        let mut store = Store::new();
        let root = case.stored(&mut store);
        let right = case.served(&mut store, root, None);
        for from in 1..TICKS - 3 {
            let served = case.served(&mut store, root, Some(from));
            let proposal = Proposal {
                original: root,
                region: &[PART].into(),
                edits: &case.edits,
            };
            for scope in [Scope::Graph, Scope::Readers] {
                let done = trial(&mut store, proposal, &panel(from, scope)).unwrap();
                let (old, new) = (&done.original.evidence, &done.candidate.evidence);
                for tick in 0..TICKS {
                    let expected =
                        [&right, &served].map(|all| pin(&all[tick as usize].to_le_bytes()));
                    let expected = expected.map(|pin| (tick >= from).then_some(pin));
                    let seen = [old, new].map(|seen| read(seen, tick));
                    assert_eq!(seen, expected, "{} {from} {tick}", case.name);
                }
                let is_same = right[from as usize..] == served[from as usize..];
                assert_eq!(*done.verdict() == Verdict::Accepted, is_same);
                rejected += u32::from(!is_same);
                let first = old.first_difference(new).map(|(tick, _)| tick);
                assert_eq!(first, (!is_same).then_some(from));
            }
        }
    }
    assert!(rejected > 100, "{rejected}");
}
#[test]
fn a_trial_reports_the_work_of_both_versions() {
    let ticks = TICKS - FROM;
    for case in cases() {
        let mut store = Store::new();
        let root = case.stored(&mut store);
        let proposal = Proposal {
            original: root,
            region: &[PART].into(),
            edits: &case.edits,
        };
        let done = trial(&mut store, proposal, &panel(FROM, Scope::Graph)).unwrap();
        let candidate = Graph::open(&store, done.receipt.candidate).unwrap();
        let sizes = [OCCURRENCES, candidate.counts().unwrap().0];
        for (effort, size) in [done.original.effort, done.candidate.effort]
            .iter()
            .zip(sizes)
        {
            // Only ticks that were compared count. What takes it up reads nothing
            // and is never told, so its first result stays without a look.
            assert_eq!(effort.examined, (size - 1) * ticks, "{}", case.name);
            assert_eq!(effort.ran + effort.reused, effort.examined);
        }
        // The history repeats, so what has no state is remembered.
        let ran = [done.original.effort.ran, done.candidate.effort.ran];
        assert_eq!(ran, case.runs, "{}", case.name);
        // It is no evidence, so it can differ without a difference.
        let span = done.receipt.span.unwrap();
        assert_eq!((span.from, span.judged), (FROM, FROM..TICKS));
    }
}
#[test]
fn a_history_that_ends_before_the_first_tick_shows_nothing() {
    let case = &cases()[3];
    let mut store = Store::new();
    let root = case.stored(&mut store);
    for from in [TICKS, TICKS + 1, u64::MAX] {
        let short = panel(from, Scope::Graph);
        assert_eq!(short.span().judged, from..from);
        let nothing = Verdict::Insufficient(Gap::Nothing.to_string());
        assert_eq!(case.tried(&mut store, root, &short), nothing);
    }
    // What is needed has to be seen from there on.
    let verdict = case.tried(&mut store, root, &panel(TICKS - 2, Scope::Graph));
    assert!(matches!(verdict, Verdict::Insufficient(_)));
}
#[test]
fn it_can_be_asked_again_in_a_later_commit() {
    let case = &cases()[3];
    let mut store = Store::new();
    let root = case.stored(&mut store);
    let proposal = Proposal {
        original: root,
        region: &[PART].into(),
        edits: &case.edits,
    };
    let contract = panel(FROM, Scope::Graph);
    let receipt = trial(&mut store, proposal, &contract).unwrap().receipt;
    let again = requalify(&mut store, &receipt, &contract).unwrap();
    assert_eq!(again.is_reproduced, Some(true));
    let versions: BTreeSet<Pin> = [0, 1, FROM]
        .map(|n| panel(n, Scope::Graph).version())
        .into();
    assert_eq!(versions.len(), 3);
    let later = [node(9, cell::SUM), row(9, 90, &[(PART, BEFORE)])];
    let later = commit(&store, &[receipt.candidate], &later).unwrap();
    let tip = later.admit(&mut store).unwrap();
    let asked = requalify_at(&mut store, &receipt, tip, 100, &contract).unwrap();
    assert_eq!(asked.check.verdict, Verdict::Accepted);
    assert_eq!(asked.check.span, receipt.span);
}
/// Any difference up to this one is allowed.
fn tolerant(most: i64) -> impl Contract<Error: std::fmt::Debug> {
    Tolerant {
        panel: panel(FROM, Scope::Readers),
        terms: Terms {
            name: format!("up to {most}"),
            version: 1,
        },
        agree: move |a: &i64, b: &i64| Agreement {
            is_within: (a - b).abs() <= most,
            difference: Some((a - b).abs() as f64),
        },
    }
}
#[test]
fn a_tolerance_measures_what_differs_from_the_later_tick_on() {
    // Its part always gives the same, and its reader lacks one tick.
    let case = &cases()[2];
    let mut store = Store::new();
    let root = case.stored(&mut store);
    let [right, late] = [None, Some(FROM)].map(|from| case.served(&mut store, root, from));
    let differences = right.iter().zip(&late).map(|(a, b)| (a - b).abs());
    let most = differences.max().unwrap();
    assert_eq!(most, given(FROM - 1));
    let proposal = Proposal {
        original: root,
        region: &[PART].into(),
        edits: &case.edits,
    };
    let done = trial(&mut store, proposal, &tolerant(most)).unwrap();
    let Verdict::Within { furthest, .. } = done.verdict() else {
        panic!("{}", done.verdict());
    };
    assert_eq!(*furthest, Some(most as f64));
    let again = requalify(&mut store, &done.receipt, &tolerant(most)).unwrap();
    assert_eq!(again.is_reproduced, Some(true));
    let strict = trial(&mut store, proposal, &tolerant(most - 1)).unwrap();
    assert_eq!(*strict.verdict(), Verdict::Rejected);
}
#[test]
fn it_is_published_with_a_receipt_that_names_the_later_tick() {
    const MAIN: &str = "main";
    let contract = panel(FROM, Scope::Graph);
    for case in [&cases()[0], &cases()[3]] {
        let mut db =
            Repository::create(std::path::Path::new(":memory:"), Durability::Device).unwrap();
        let first = commit(&Store::new(), &[], &case.first()).unwrap();
        db.publish(MAIN, &first, &[]).unwrap();
        let root = first.pin();
        let proposal = Proposal {
            original: root,
            region: &[PART].into(),
            edits: &case.edits,
        };
        let done = substitute(&mut db, MAIN, proposal, &contract).unwrap();
        if !case.is_same_later {
            assert_eq!(*done.verdict(), Verdict::Rejected);
            assert_eq!(db.head(MAIN).unwrap(), Some(root));
            continue;
        }
        let made = done.receipt.candidate;
        assert_eq!(db.head(MAIN).unwrap(), Some(made));
        let kept = receipts(&db, made).unwrap().remove(0);
        assert_eq!(kept, done.receipt);
        let span = kept.span.clone().unwrap();
        assert_eq!((span.from, span.judged), (FROM, FROM..TICKS));
        // Asked again from what is stored, and only about that tick.
        let mut store = db.load(Verify::Now).unwrap();
        let again = requalify(&mut store, &kept, &contract).unwrap();
        assert_eq!(*again.trial.verdict(), Verdict::Accepted);
        assert_eq!(again.is_reproduced, Some(true));
        let start = requalify(&mut store, &kept, &panel(0, Scope::Graph));
        assert!(matches!(start, Err(Refusal::OtherStart { .. })));
    }
}
