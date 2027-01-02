#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Accepted, rejected, or not enough to tell.
use knotrail::{
    compute::{Call, Operations, Options, Refusal as Stopped, Wait, CAUSE_VERSION},
    ordered2::*,
    pin,
    substitution::*,
    Error, Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};

const MAIN: &str = "main";

/// Waits until something is observed.
const GIVEN: &str = "Given";
const SUM: &str = "Sum";
const TWICE: &str = "Twice";
/// Role of a use that reads the tick before, or nothing at the first one.
const BEFORE: &str = "Before";
const NOW: &str = "Now";

/// The occurrences: two inputs, the region, and a reader of each of its parts.
const A: Id = 1;
const B: Id = 2;
const INNER: Id = 3;
const OUTER: Id = 4;
const READS_OUTER: Id = 5;
const READS_INNER: Id = 6;
/// The uses by which those two read the region.
const OUTER_USE: Id = 14;
const INNER_USE: Id = 15;

struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/verdict/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn waits(&self, call: &Call<'_, i64>) -> Result<Vec<Wait>, Self::Error> {
        let is_open = call.node.record.label == GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let sum: i64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        match call.node.record.label {
            GIVEN => call.observed.copied().ok_or(()),
            SUM => Ok(sum),
            TWICE => Ok(sum * 2),
            _ => Err(()),
        }
    }
}
/// An operation: its label, and for each use what it reads and in what role.
type Formula = (&'static str, &'static [(Id, &'static str)]);
fn put(id: Id, first_use: Id, (label, uses): Formula) -> [Edit; 2] {
    let wire = |(edge, (target, role)): (Id, &(Id, &str))| EdgeDecl {
        id: edge,
        target: *target,
        port: 0,
        weight: 1.,
        body: Body::new(role, edge, &[]).unwrap(),
    };
    [
        Edit::PutNode(id, Body::new(label, id, &[]).unwrap()),
        Edit::SetRow(id, (first_use..).zip(uses).map(wire).collect()),
    ]
}
/// 3 = 1 + 1 and 4 = 3 + 2.
fn sheet() -> Vec<Edit> {
    [
        put(A, 0, (GIVEN, &[])),
        put(B, 0, (GIVEN, &[])),
        put(INNER, 10, (SUM, &[(A, NOW), (A, NOW)])),
        put(OUTER, 12, (SUM, &[(INNER, NOW), (B, NOW)])),
        put(READS_OUTER, OUTER_USE, (SUM, &[(OUTER, NOW)])),
        put(READS_INNER, INNER_USE, (SUM, &[(INNER, NOW)])),
    ]
    .concat()
}
/// What is observed for the two inputs in one tick.
type Tick = [Option<i64>; 2];
const FULL: &[Tick] = &[[Some(0), Some(0)], [Some(7), Some(1)]];
const WAITING: &[Tick] = &[[None, Some(3)], [None, None]];
fn panel(ticks: &[Tick], needed: u64) -> Panel<Sheet, impl Fn() -> Sheet> {
    let given = |tick: &Tick| [A, B].into_iter().zip(*tick);
    let observe = |tick| given(tick).filter_map(|(id, value)| Some((id, value?)));
    Panel {
        operations: || Sheet,
        options: Options {
            operations: 1000,
            workers: 1,
            remembered: 0,
            ..Options::DEFAULT
        },
        observations: ticks.iter().map(|tick| observe(tick).collect()).collect(),
        from: 0,
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed,
    }
}

fn insufficient(point: Point, seen: u64, needed: u64) -> Verdict {
    Verdict::Insufficient(
        Gap::Values {
            point,
            seen,
            needed,
        }
        .to_string(),
    )
}
fn stored() -> (Repository, Pin) {
    let mut db = Repository::create(Path::new(":memory:"), Durability::Device).unwrap();
    let first = commit(&Store::new(), &[], &sheet()).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    (db, root)
}
/// Replace the inner part of the region.
fn inner(root: Pin, edits: &[Edit]) -> Proposal<'_> {
    static REGION: LazyLock<BTreeSet<Id>> = LazyLock::new(|| [INNER].into());
    Proposal {
        original: root,
        region: &REGION,
        edits,
    }
}
/// The same as 1 + 1 as long as 1 keeps its value.
const LATE: Formula = (SUM, &[(A, NOW), (A, BEFORE)]);

#[test]
fn agreement_becomes_enough_and_a_later_observation_can_still_undo_it() {
    let (mut db, root) = stored();
    let edits = put(INNER, 40, LATE);
    let steady: &[Tick] = &[[Some(0), Some(4)], [Some(0), Some(5)]];
    let branch = |db: &Repository| (db.head(MAIN).unwrap(), receipts(db, root).unwrap().len());

    // Too little to tell: nothing is published, and it can be asked again.
    let short = substitute(&mut db, MAIN, inner(root, &edits), &panel(&steady[..1], 2)).unwrap();
    assert_eq!(*short.verdict(), insufficient(Point::Use(12), 1, 2));
    assert_eq!(branch(&db), (Some(root), 0));
    short.receipt.keep(&mut db).unwrap();
    let kept = receipts(&db, root).unwrap().remove(0);
    assert_eq!(kept, short.receipt);
    let mut store = db.load(Verify::Now).unwrap();
    let same = requalify(&mut store, &kept, &panel(&steady[..1], 2)).unwrap();
    assert_eq!(same.is_reproduced, Some(true));
    let reworded = Receipt {
        verdict: Verdict::Insufficient("something else".into()),
        ..kept.clone()
    };
    let reworded = requalify(&mut store, &reworded, &panel(&steady[..1], 2)).unwrap();
    assert_eq!(reworded.is_reproduced, Some(false));

    // Another tick is enough.
    let enough = requalify(&mut store, &kept, &panel(steady, 2)).unwrap();
    assert_eq!(*enough.trial.verdict(), Verdict::Accepted);
    assert_eq!(enough.is_reproduced, None);
    let done = substitute(&mut db, MAIN, inner(root, &edits), &panel(steady, 2)).unwrap();
    assert_eq!(*done.verdict(), Verdict::Accepted);
    assert_eq!(branch(&db), (Some(done.receipt.candidate), 2));

    // A stricter contract takes that back, and one more observation refutes it,
    // however much was demanded.
    let stricter = requalify(&mut store, &done.receipt, &panel(steady, 3)).unwrap();
    assert_eq!(
        *stricter.trial.verdict(),
        insufficient(Point::Use(12), 2, 3)
    );
    let longer = [steady, &[[Some(7), Some(5)]]].concat();
    for needed in [0, 3, 100] {
        let refuted = requalify(&mut store, &done.receipt, &panel(&longer, needed)).unwrap();
        assert_eq!(*refuted.trial.verdict(), Verdict::Rejected);
        let (a, b) = (&refuted.trial.original, &refuted.trial.candidate);
        let difference = a.evidence.first_difference(&b.evidence);
        assert_eq!(difference.map(|(tick, _)| tick), Some(2));
    }
    assert_eq!(done.receipt.verdict, Verdict::Accepted);
}
/// What a formula gives at a tick, or None while it waits.
fn value(formulas: [Formula; 2], ticks: &[Tick], tick: usize, id: Id) -> Option<i64> {
    let (label, uses) = match id {
        A => return ticks[tick][0],
        B => return ticks[tick][1],
        INNER => formulas[0],
        _ => formulas[1],
    };
    let mut sum = 0;
    for (target, role) in uses {
        match *role == BEFORE {
            true if tick == 0 => {}
            true => sum += value(formulas, ticks, tick - 1, *target)?,
            false => sum += value(formulas, ticks, tick, *target)?,
        }
    }
    Some(if label == TWICE { sum * 2 } else { sum })
}
#[test]
fn every_small_trial_ends_as_a_plain_evaluation_says() {
    let old: [Formula; 2] = [
        (SUM, &[(A, NOW), (A, NOW)]),
        (SUM, &[(INNER, NOW), (B, NOW)]),
    ];
    let inners: [Formula; 4] = [old[0], (TWICE, &[(A, NOW)]), LATE, (SUM, &[(A, NOW)])];
    let outers: [Formula; 4] = [
        old[1],
        (SUM, &[(B, NOW), (A, NOW), (A, NOW)]),
        (SUM, &[(INNER, NOW), (B, BEFORE)]),
        (TWICE, &[(INNER, NOW)]),
    ];
    let mut store = Store::new();
    let root = commit(&store, &[], &sheet()).unwrap();
    let root = root.admit(&mut store).unwrap();
    let given = [None, Some(0), Some(5)];
    let any: Vec<Tick> = given.iter().flat_map(|a| given.map(|b| [*a, b])).collect();
    let mut verdicts = [0; 3];
    for new in inners.iter().flat_map(|i| outers.map(|o| [*i, o])) {
        let edits = [put(INNER, 40, new[0]), put(OUTER, 50, new[1])].concat();
        for ticks in any.iter().flat_map(|a| any.iter().map(|b| [*a, *b])) {
            let seen = |formulas, id| [0, 1].map(|tick| value(formulas, &ticks, tick, id));
            let is_equal = [INNER, OUTER]
                .iter()
                .all(|id| seen(old, *id) == seen(new, *id));
            let values = |id| seen(old, id).iter().flatten().count() as u64;
            let mut panel = panel(&ticks, 0);
            if values(OUTER) % 2 == 0 {
                panel.scope = Scope::Readers;
            }
            let proposal = Proposal {
                original: root,
                region: &[INNER, OUTER].into(),
                edits: &edits,
            };
            let done = trial(&mut store, proposal, &panel).unwrap();
            for needed in 0..3 {
                panel.needed = needed;
                let verdict = panel.judge(&done.original.evidence, &done.candidate.evidence);
                assert!(needed > 0 || verdict == *done.verdict());
                let (kind, expected) = if !is_equal {
                    (0, Verdict::Rejected)
                } else if values(OUTER) < needed {
                    let point = Point::Use(OUTER_USE);
                    (1, insufficient(point, values(OUTER), needed))
                } else if values(INNER) < needed {
                    let point = Point::Use(INNER_USE);
                    (1, insufficient(point, values(INNER), needed))
                } else {
                    (2, Verdict::Accepted)
                };
                assert_eq!(verdict, expected, "{new:?} {ticks:?} {needed}");
                verdicts[kind] += 1;
            }
        }
    }
    assert!(verdicts.iter().all(|n| *n > 100), "{verdicts:?}");
}
/// Everything two points can show in up to two ticks.
fn behaviours(points: &[Point]) -> Vec<Behaviour> {
    let values = [None, Some([1; 32]), Some([2; 32])];
    let mut ticks = vec![BTreeMap::new()];
    for point in points {
        let with = |tick: &BTreeMap<Point, Seen>| {
            values.map(|value| {
                let mut tick = tick.clone();
                tick.insert(*point, Seen { port: 0, value });
                tick
            })
        };
        ticks = ticks.iter().flat_map(with).collect();
    }
    let one = ticks.iter().map(|a| vec![a.clone()]);
    let two = ticks
        .iter()
        .flat_map(|a| ticks.iter().map(|b| vec![a.clone(), b.clone()]));
    let all = std::iter::once(vec![]).chain(one).chain(two);
    all.map(Behaviour).collect()
}
#[test]
fn a_panel_counts_values_at_uses_and_watched_occurrences_only() {
    let points = [Point::Use(7), Point::Occurrence(8)];
    for points in [&points[..], &points[..1], &points[1..]] {
        let all = behaviours(points);
        for (needed, is_watched) in (0..4).flat_map(|n| [(n, false), (n, true)]) {
            let mut panel = panel(FULL, needed);
            panel.watched.extend(is_watched.then_some(8));
            for (a, b) in all.iter().flat_map(|a| all.iter().map(move |b| (a, b))) {
                let counted = |p: &&Point| is_watched || **p == Point::Use(7);
                let values = |p| a.0.iter().filter(|t| t[p].value.is_some()).count() as u64;
                let fewest = points.iter().filter(counted).map(values).min();
                let is_enough = !a.0.is_empty() && fewest.is_some_and(|n| n >= needed);
                let verdict = panel.judge(a, b);
                match (a == b, is_enough) {
                    (false, _) => assert_eq!(verdict, Verdict::Rejected),
                    (true, true) => assert_eq!(verdict, Verdict::Accepted),
                    (true, false) => {
                        let gap = panel.gap(a).unwrap();
                        assert_eq!(verdict, Verdict::Insufficient(gap.to_string()));
                        assert_eq!(gap == Gap::Nothing, a.0.is_empty() || fewest.is_none());
                    }
                }
            }
        }
    }
}
#[test]
fn what_is_demanded_is_part_of_the_contract() {
    let versions: BTreeSet<Pin> = (0..4).map(|n| panel(FULL, n).version()).collect();
    assert_eq!(versions.len(), 4);
    // It is told apart from the panel that had no demands, whose version is
    // otherwise made of the same bytes here.
    assert_ne!(panel(&[], 0).version(), Earlier(&[[None; 2]]).version());
    let (_, root) = stored();
    let mut store = Store::new();
    let first = commit(&store, &[], &sheet()).unwrap();
    assert_eq!(first.admit(&mut store).unwrap(), root);
    let edits = put(INNER, 40, LATE);
    // Without any tick, not even a demand for nothing is met.
    let nothing = trial(&mut store, inner(root, &edits), &panel(&[], 0)).unwrap();
    let expected = Verdict::Insufficient(Gap::Nothing.to_string());
    assert_eq!(*nothing.verdict(), expected);
    // Waiting together is enough only for someone who says so.
    for (needed, expected) in [
        (0, Verdict::Accepted),
        (1, insufficient(Point::Use(12), 0, 1)),
    ] {
        let waiting = trial(&mut store, inner(root, &edits), &panel(WAITING, needed)).unwrap();
        assert_eq!(*waiting.verdict(), expected);
    }
}

/// Receipts written by v0.6.1, with what they recorded.
const STORED: [(&[u8], Formula, &[Tick], Verdict); 3] = [
    (
        include_bytes!("data/receipt-1-accepted.bin"),
        (TWICE, &[(A, NOW)]),
        FULL,
        Verdict::Accepted,
    ),
    (
        include_bytes!("data/receipt-1-rejected.bin"),
        (SUM, &[(A, NOW)]),
        FULL,
        Verdict::Rejected,
    ),
    // Both versions waited all the time. That was enough then.
    (
        include_bytes!("data/receipt-1-waiting.bin"),
        (SUM, &[(A, NOW)]),
        WAITING,
        Verdict::Accepted,
    ),
];
/// The panel as it was in v0.6.1.
struct Earlier<'a>(&'a [Tick]);
impl Contract for Earlier<'_> {
    type Evidence = Behaviour;
    type Error = Stopped<()>;
    fn version(&self) -> Pin {
        let mut bytes = b"knotrail.substitution.panel.1".to_vec();
        bytes.extend(Sheet.version());
        bytes.push(0);
        bytes.extend(0u64.to_le_bytes());
        for tick in self.0 {
            let given: Vec<_> = [A, B].into_iter().zip(tick).collect();
            let given = given
                .iter()
                .filter_map(|(id, value)| Some((id, (**value)?)));
            bytes.extend((given.clone().count() as u64).to_le_bytes());
            for (id, value) in given {
                bytes.extend(id.to_le_bytes());
                bytes.extend(Sheet.identity(&value));
            }
        }
        pin(&bytes)
    }
    fn span(&self) -> Span {
        panel(self.0, 0).span()
    }
    fn observe(&self, version: &mut Version<'_>) -> Result<Behaviour, Stopped<()>> {
        panel(self.0, 0).observe(version)
    }
    fn judge(&self, original: &Behaviour, candidate: &Behaviour) -> Verdict {
        match original == candidate {
            true => Verdict::Accepted,
            false => Verdict::Rejected,
        }
    }
    /// Every point in full, also those that do not count.
    fn encode(&self, evidence: &Behaviour) -> Vec<u8> {
        let mut bytes = vec![];
        for tick in &evidence.0 {
            bytes.extend((tick.len() as u64).to_le_bytes());
            for (point, seen) in tick {
                let (kind, id) = match point {
                    Point::Use(id) => (0, id),
                    Point::Occurrence(id) => (1, id),
                };
                bytes.push(kind);
                bytes.extend(id.to_le_bytes());
                bytes.extend(seen.port.to_le_bytes());
                bytes.push(seen.value.is_some().into());
                bytes.extend(seen.value.unwrap_or_default());
            }
        }
        bytes
    }
}
#[test]
fn receipts_of_the_first_format_keep_their_exact_meaning() {
    let (mut db, root) = stored();
    let note = |bytes: &[u8]| Note {
        kind: "substitution".into(),
        data: bytes.to_vec(),
    };
    let notes = STORED.map(|(bytes, ..)| note(bytes));
    db.add_notes(&notes).unwrap();
    let kept = receipts(&db, root).unwrap();
    assert_eq!(kept.len(), STORED.len());
    let mut store = db.load(Verify::Now).unwrap();
    for (receipt, (_, formula, ticks, verdict)) in kept.iter().zip(STORED) {
        assert_eq!(receipt.verdict, verdict);
        assert_eq!(receipt.region, [INNER].into());
        assert_eq!(receipt.edits, put(INNER, 40, formula));
        // The same bytes of evidence, under the same contract.
        let again = requalify(&mut store, receipt, &Earlier(ticks)).unwrap();
        assert_eq!(again.is_reproduced, Some(true));
        // Other evidence can come from other causes, unless these are the same.
        for (causes, expected) in [(receipt.causes, None), (CAUSE_VERSION, Some(false))] {
            let other = Receipt {
                causes,
                before: vec![],
                ..receipt.clone()
            };
            let again = requalify(&mut store, &other, &Earlier(ticks)).unwrap();
            assert_eq!(again.is_reproduced, expected);
            assert_eq!(again.trial.receipt.causes, CAUSE_VERSION);
        }
        // The panel of today is another contract.
        let today = requalify(&mut store, receipt, &panel(ticks, 1)).unwrap();
        assert_eq!(today.is_reproduced, None);
        let expected = match ticks == WAITING {
            true => insufficient(Point::Use(12), 0, 1),
            false => verdict,
        };
        assert_eq!(*today.trial.verdict(), expected);
        // Written again, it says the same.
        let bytes = receipt.encode().unwrap();
        assert_eq!(Receipt::decode(&bytes).as_ref(), Ok(receipt));
    }
}
#[test]
fn a_first_receipt_with_another_verdict_or_length_is_refused() {
    for (bytes, .., verdict) in STORED {
        let (last, body) = bytes.split_last().unwrap();
        assert_eq!(*last == 1, verdict == Verdict::Accepted);
        for code in 2..=u8::MAX {
            let unknown = [body, &[code]].concat();
            assert_eq!(Receipt::decode(&unknown), Err(Error::Invalid));
        }
        // It cannot borrow what only the second format has.
        let reason = [body, &[2], &0u64.to_le_bytes()].concat();
        let sealed = [bytes, &pin(bytes)].concat();
        for wrong in [reason, sealed, [bytes, &[0]].concat()] {
            assert_eq!(Receipt::decode(&wrong), Err(Error::Invalid));
        }
        for len in 0..bytes.len() {
            assert!(Receipt::decode(&bytes[..len]).is_err());
        }
    }
}
#[test]
fn evidence_does_not_grow_with_the_rest_of_the_graph() {
    let points = |count: Id| -> Behaviour {
        let seen = |n: u8| Seen {
            port: 0,
            value: Some([n; 32]),
        };
        let outside = (100..100 + count).map(|id| (Point::Occurrence(id), seen(1)));
        let region = [
            (Point::Use(OUTER_USE), seen(2)),
            (Point::Occurrence(8), seen(3)),
        ];
        Behaviour(vec![outside.chain(region).collect(); 3])
    };
    let mut panel = panel(FULL, 1);
    panel.watched.insert(8);
    let few = panel.encode(&points(1));
    let many = panel.encode(&points(1000));
    assert_eq!(few.len(), many.len());
    // It still tells apart whatever differs, wherever it is.
    let known = points(1000);
    let mut all = BTreeSet::from([many]);
    for at in [
        Point::Occurrence(777),
        Point::Occurrence(8),
        Point::Use(OUTER_USE),
    ] {
        for tick in 0..known.0.len() {
            let waiting = |seen: &mut Seen| seen.value = None;
            let ported = |seen: &mut Seen| seen.port = 1;
            let valued = |seen: &mut Seen| seen.value = Some([9; 32]);
            for change in [waiting, ported, valued] as [fn(&mut Seen); 3] {
                let mut other = known.clone();
                change(other.0[tick].get_mut(&at).unwrap());
                assert!(all.insert(panel.encode(&other)), "{at} {tick}");
            }
        }
    }
    for (missing, count) in [(points(999), 28), (Behaviour(vec![]), 29)] {
        assert!(all.insert(panel.encode(&missing)));
        assert_eq!(all.len(), count + 1);
    }
}
/// Receipts of the second format, written by v0.7.7, with what was demanded.
#[test]
fn receipts_of_the_second_format_are_read_and_written_the_same() {
    let right: Formula = (TWICE, &[(A, NOW)]);
    let wrong: Formula = (SUM, &[(A, NOW)]);
    let missing = insufficient(Point::Use(12), 2, 3);
    let (_, root) = stored();
    let mut store = Store::new();
    let first = commit(&store, &[], &sheet()).unwrap();
    assert_eq!(first.admit(&mut store).unwrap(), root);
    let accepted = include_bytes!("data/receipt-2-accepted.bin");
    let rejected = include_bytes!("data/receipt-2-rejected.bin");
    let open = include_bytes!("data/receipt-2-insufficient.bin");
    for (bytes, formula, needed, verdict) in [
        (&accepted[..], right, 2, Verdict::Accepted),
        (rejected, wrong, 2, Verdict::Rejected),
        (open, right, 3, missing),
    ] {
        let receipt = Receipt::decode(bytes).unwrap();
        assert_eq!(receipt.verdict, verdict);
        assert_eq!(receipt.edits, put(INNER, 40, formula));
        assert_eq!(receipt.encode().unwrap(), bytes);
        // The panel keeps less now, so it is another contract that agrees.
        let today = requalify(&mut store, &receipt, &panel(FULL, needed)).unwrap();
        assert_eq!(today.is_reproduced, None);
        assert_eq!(*today.trial.verdict(), verdict);
        let kept = &today.trial.receipt;
        assert!(kept.before.len() < receipt.before.len());
    }
}
/// These were written before the results of a graph were kept between calls.
#[test]
fn receipts_that_were_written_before_are_reproduced() {
    let (_, root) = stored();
    let mut store = Store::new();
    let first = commit(&store, &[], &sheet()).unwrap();
    assert_eq!(first.admit(&mut store).unwrap(), root);
    for (bytes, needed) in [
        (&include_bytes!("data/receipt-4-accepted.bin")[..], 2),
        (include_bytes!("data/receipt-4-rejected.bin"), 2),
        (include_bytes!("data/receipt-4-insufficient.bin"), 3),
    ] {
        let receipt = Receipt::decode(bytes).unwrap();
        assert_eq!(receipt.causes, CAUSE_VERSION);
        assert_eq!(receipt.encode().unwrap(), bytes);
        let contract = panel(FULL, needed);
        let again = requalify(&mut store, &receipt, &contract).unwrap();
        assert_eq!(again.is_reproduced, Some(true));
        assert_eq!(again.trial.receipt.verdict, receipt.verdict);
    }
}
/// The bytes with the digest that belongs to them.
fn sealed(content: &[u8]) -> Vec<u8> {
    [content, &pin(content)].concat()
}
#[test]
fn a_receipt_with_any_damage_is_refused() {
    let known = Receipt::decode(STORED[0].0).unwrap();
    let reasons = ["", "no discount yet", "zu wenig für ein Urteil"];
    let reasons = reasons.map(|text| Verdict::Insufficient(text.into()));
    let verdicts = [Verdict::Accepted, Verdict::Rejected].into_iter();
    for verdict in verdicts.chain(reasons) {
        let receipt = Receipt {
            verdict: verdict.clone(),
            ..known.clone()
        };
        let bytes = receipt.encode().unwrap();
        assert_eq!(Receipt::decode(&bytes), Ok(receipt));
        for len in 0..bytes.len() {
            assert!(Receipt::decode(&bytes[..len]).is_err());
        }
        assert!(Receipt::decode(&[&bytes[..], &[0]].concat()).is_err());
        let mut damaged = bytes.clone();
        for (at, bit) in (0..bytes.len()).flat_map(|at| (0..8).map(move |bit| (at, bit))) {
            damaged[at] ^= 1 << bit;
            assert!(Receipt::decode(&damaged).is_err(), "{at} {bit}");
            damaged[at] ^= 1 << bit;
        }
        // Whole, but not something that this version understands.
        let content = &bytes[..bytes.len() - pin(&[]).len()];
        assert_eq!(sealed(content), bytes);
        assert!(Receipt::decode(&sealed(&[content, &[0]].concat())).is_err());
        let Verdict::Insufficient(reason) = verdict else {
            let (_, body) = content.split_last().unwrap();
            for code in 2..=u8::MAX {
                let unknown = sealed(&[body, &[code]].concat());
                assert!(Receipt::decode(&unknown).is_err());
            }
            continue;
        };
        if !reason.is_empty() {
            let mut garbled = content.to_vec();
            *garbled.last_mut().unwrap() = 0xff;
            assert_eq!(Receipt::decode(&sealed(&garbled)), Err(Error::Invalid));
        }
    }
}
