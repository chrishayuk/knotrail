#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Replacements that are close enough in the consumer's own terms.
use knotrail::{
    compute::{Call, Operations, Options, Refusal as Stopped, Wait},
    ordered2::*,
    pin,
    substitution::*,
    Error, Id, Pin,
};
use std::{collections::BTreeSet, path::Path};

const MAIN: &str = "main";
const HISTORY: usize = 100;
/// How far two numbers may be apart here.
const ALLOWED: f64 = 0.1;
const NAME: &str = "absolute difference up to 0.1";
/// How far the approximation is off, for each unit of its input.
const OFF: f64 = 1. / 64.;
mod cell {
    /// Waits until something is observed.
    pub const GIVEN: &str = "Given";
    pub const SUM: &str = "Sum";
    /// A little more than the sum.
    pub const ABOUT: &str = "About";
    /// Not a number.
    pub const BROKEN: &str = "Broken";
    pub const THOUSANDFOLD: &str = "Thousandfold";
}
struct Sheet;
impl Operations for Sheet {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/tolerance/1")
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, ()> {
        let is_open = call.node.record.label == cell::GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        Ok(match call.node.record.label {
            cell::GIVEN => *call.observed.ok_or(())?,
            cell::SUM => sum,
            cell::ABOUT => sum * (1. + OFF),
            cell::BROKEN => f64::NAN,
            cell::THOUSANDFOLD => sum * 1000.,
            _ => return Err(()),
        })
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn wire(id: Id, target: Id, port: u32) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port,
        weight: 1.,
        body: Body::new("Reads", id, &[]).unwrap(),
    }
}
fn row(owner: Id, id: Id, target: Id) -> Edit {
    Edit::SetRow(owner, vec![wire(id, target, 0)])
}
/// A chain: 1 is given and waits, 2 to 4 pass it on. 9 is given too.
fn chain() -> Vec<Edit> {
    vec![
        node(1, cell::GIVEN),
        node(9, cell::GIVEN),
        node(2, cell::SUM),
        node(3, cell::SUM),
        node(4, cell::SUM),
        row(2, 10, 1),
        row(3, 11, 2),
        row(4, 12, 3),
    ]
}
fn terms() -> Terms {
    Terms {
        name: NAME.into(),
        version: 1,
    }
}
fn agree(a: &f64, b: &f64) -> Agreement {
    let difference = (a - b).abs();
    Agreement {
        // Says yes to what is not a number, as a careless consumer would.
        is_within: difference <= ALLOWED || difference.is_nan(),
        difference: Some(difference),
    }
}
type Agree = fn(&f64, &f64) -> Agreement;
type Close<F> = Tolerant<Sheet, F, Agree>;
fn exact(ticks: &[f64], needed: u64) -> Panel<Sheet, impl Fn() -> Sheet> {
    Panel {
        operations: || Sheet,
        options: Options {
            operations: 1000,
            workers: 1,
            remembered: 0,
            ..Options::DEFAULT
        },
        observations: ticks.iter().map(|n| vec![(1, *n)]).collect(),
        from: 0,
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed,
    }
}
fn close(ticks: &[f64]) -> Close<impl Fn() -> Sheet> {
    Tolerant {
        panel: exact(ticks, ticks.len() as u64),
        terms: terms(),
        agree,
    }
}
fn within(furthest: Option<f64>) -> Verdict {
    Verdict::Within {
        terms: terms(),
        furthest,
    }
}
fn stored() -> (Repository, Pin) {
    let mut db = Repository::create(Path::new(":memory:"), Durability::Device).unwrap();
    let first = commit(&Store::new(), &[], &chain()).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    (db, root)
}
type Tried = Result<Trial<Values<f64>>, Refusal<Stopped<()>>>;
fn tried<F: Fn() -> Sheet>(from: Pin, region: &[Id], edits: &[Edit], how: &Close<F>) -> Tried {
    let mut store = Store::new();
    let root = commit(&store, &[], &chain()).unwrap();
    assert_eq!(root.admit(&mut store).unwrap(), from);
    let proposal = Proposal {
        original: from,
        region: &region.iter().copied().collect(),
        edits,
    };
    trial(&mut store, proposal, how)
}
const TICKS: &[f64] = &[0., 1., 4.];
/// The largest input there is 4.
const FURTHEST: f64 = 4. * OFF;

#[test]
fn close_enough_is_published_and_never_looks_exact() {
    let (mut db, root) = stored();
    let about = [node(2, cell::ABOUT)];
    let proposal = Proposal {
        original: root,
        region: &[2].into(),
        edits: &about,
    };
    let refused = substitute(&mut db, MAIN, proposal, &exact(TICKS, 3)).unwrap();
    assert_eq!(*refused.verdict(), Verdict::Rejected);
    assert_eq!(db.head(MAIN).unwrap(), Some(root));

    let done = substitute(&mut db, MAIN, proposal, &close(TICKS)).unwrap();
    assert_eq!(*done.verdict(), within(Some(FURTHEST)));
    assert_ne!(*done.verdict(), Verdict::Accepted);
    assert_eq!(db.head(MAIN).unwrap(), Some(done.receipt.candidate));
    let said = done.verdict().to_string();
    assert!(said.contains(NAME) && said.contains("0.0625"), "{said}");
    let kept = receipts(&db, root).unwrap();
    assert_eq!(kept, std::slice::from_ref(&done.receipt));
    let mut store = db.load(Verify::Now).unwrap();
    let again = requalify(&mut store, &kept[0], &close(TICKS)).unwrap();
    assert_eq!(again.is_reproduced, Some(true));
    // Asked for more, the exact panel does not agree.
    let strict = requalify(&mut store, &kept[0], &exact(TICKS, 3)).unwrap();
    assert_eq!(strict.is_reproduced, None);
    assert_eq!(*strict.trial.verdict(), Verdict::Rejected);
}
#[test]
fn equal_results_under_terms_still_name_the_terms() {
    let (_, root) = stored();
    // Another declaration, the same numbers.
    let same = [node(2, cell::SUM), row(2, 20, 1)];
    let done = tried(root, &[2], &same, &close(TICKS)).unwrap();
    assert_eq!(*done.verdict(), within(None));
    assert_eq!(
        done.original.evidence.behaviour,
        done.candidate.evidence.behaviour
    );
}
#[test]
fn what_the_terms_cannot_allow_is_rejected() {
    let (_, root) = stored();
    let judged = |region: &[Id], edits: &[Edit], ticks: &[f64]| {
        let how = close(ticks);
        let done = tried(root, region, edits, &how).unwrap();
        let found = how.compare(&done.original.evidence, &done.candidate.evidence);
        (done.receipt.verdict, found.beyond, found.furthest)
    };
    let about = [node(2, cell::ABOUT)];
    // A later input brings it further apart than allowed.
    let later = [TICKS, &[8.]].concat();
    let first = Some((3, Point::Use(11)));
    assert_eq!(
        judged(&[2], &about, &later),
        (Verdict::Rejected, first, Some(8. * OFF))
    );
    // Not a number, although the comparison let it pass.
    let broken = [node(2, cell::BROKEN)];
    let first = Some((0, Point::Use(11)));
    assert_eq!(
        judged(&[2], &broken, TICKS),
        (Verdict::Rejected, first, None)
    );
    // One waits and the other does not.
    let waiting = [node(2, cell::GIVEN)];
    assert_eq!(
        judged(&[2], &waiting, TICKS),
        (Verdict::Rejected, first, None)
    );
    // The same number at another port.
    let other = [Edit::ReplaceEdge(wire(11, 2, 1))];
    assert_eq!(
        judged(&[2], &other, TICKS),
        (Verdict::Rejected, first, None)
    );
}
#[test]
fn terms_do_not_make_up_for_missing_evidence() {
    let (_, root) = stored();
    let about = [node(2, cell::ABOUT)];
    let mut short = close(&TICKS[..2]);
    short.panel.needed = 3;
    let done = tried(root, &[2], &about, &short).unwrap();
    let gap = Gap::Values {
        point: Point::Use(11),
        seen: 2,
        needed: 3,
    };
    assert_eq!(*done.verdict(), Verdict::Insufficient(gap.to_string()));
    let nothing = Verdict::Insufficient(Gap::Nothing.to_string());
    let done = tried(root, &[2], &about, &close(&[])).unwrap();
    assert_eq!(*done.verdict(), nothing);
    // Nothing reads the end of the chain.
    let done = tried(root, &[4], &[node(4, cell::ABOUT)], &close(TICKS)).unwrap();
    assert_eq!(*done.verdict(), nothing);
}
#[test]
fn a_later_edit_can_make_a_small_difference_large() {
    let (mut db, root) = stored();
    let proposal = Proposal {
        original: root,
        region: &[2].into(),
        edits: &[node(2, cell::ABOUT)],
    };
    let done = substitute(&mut db, MAIN, proposal, &close(TICKS)).unwrap();
    let mut store = db.load(Verify::Now).unwrap();
    let made = done.receipt.candidate;
    let later = commit(&store, &[made], &[node(4, cell::THOUSANDFOLD)]).unwrap();
    let tip = later.admit(&mut store).unwrap();
    let mut ask = |commit, scope| {
        let mut how = close(TICKS);
        how.panel.scope = scope;
        let asked = requalify_at(&mut store, &done.receipt, commit, HISTORY, &how).unwrap();
        asked.check.verdict
    };
    assert_eq!(ask(made, Scope::Graph), within(Some(FURTHEST)));
    assert_eq!(ask(tip, Scope::Graph), Verdict::Rejected);
    // Only what is read from the region is compared here, not what became of it.
    assert_eq!(ask(tip, Scope::Readers), within(Some(FURTHEST)));
}
#[test]
fn tolerances_add_up_and_no_receipt_says_otherwise() {
    let (mut db, root) = stored();
    let mut publish = |original, region: Id, edits: &[Edit]| {
        let proposal = Proposal {
            original,
            region: &[region].into(),
            edits,
        };
        let done = substitute(&mut db, MAIN, proposal, &close(TICKS)).unwrap();
        assert!(matches!(done.verdict(), Verdict::Within { .. }));
        done.receipt
    };
    let both = [node(2, cell::ABOUT), node(3, cell::ABOUT)];
    let first = publish(root, 2, &both[..1]);
    let second = publish(first.candidate, 3, &both[1..]);
    // Each is close to the graph without it, and both together are too far.
    let mut store = db.load(Verify::Now).unwrap();
    for receipt in [&first, &second] {
        let tip = second.candidate;
        let asked = requalify_at(&mut store, receipt, tip, HISTORY, &close(TICKS)).unwrap();
        assert!(matches!(asked.check.verdict, Verdict::Within { .. }));
        assert_eq!(asked.check.receipt, receipt.identity().unwrap());
    }
    let done = tried(root, &[2, 3], &both, &close(TICKS)).unwrap();
    assert_eq!(*done.verdict(), Verdict::Rejected);
}
#[test]
fn the_terms_are_part_of_the_contract_and_of_the_evidence() {
    let make = |name: &str, version| Tolerant {
        terms: Terms {
            name: name.into(),
            version,
        },
        ..close(TICKS)
    };
    let versions = [
        close(TICKS).version(),
        make("another", 1).version(),
        make(NAME, 2).version(),
        make("", 1).version(),
        close(&TICKS[..2]).version(),
        exact(TICKS, 3).version(),
    ];
    assert_eq!(BTreeSet::from(versions).len(), versions.len());
    // A rejected trial names them as well.
    let (_, root) = stored();
    let done = tried(root, &[2], &[node(2, cell::BROKEN)], &close(TICKS)).unwrap();
    for side in [&done.receipt.before, &done.receipt.after] {
        assert!(side.windows(NAME.len()).any(|part| part == NAME.as_bytes()));
    }
}
/// The bytes with the digest that belongs to them.
fn sealed(content: &[u8]) -> Vec<u8> {
    [content, &pin(content)].concat()
}
#[test]
fn a_receipt_within_terms_never_passes_for_an_exact_one() {
    let (_, root) = stored();
    let done = tried(root, &[2], &[node(2, cell::ABOUT)], &close(TICKS)).unwrap();
    let with = |verdict| Receipt {
        verdict,
        ..done.receipt.clone()
    };
    let magic = |format| format!("knotrail.substitution.receipt.{format}");
    let starts = |bytes: &[u8], format| bytes[8..].starts_with(magic(format).as_bytes());
    assert!(starts(&with(Verdict::Accepted).encode().unwrap(), 4));
    for furthest in [None, Some(0.), Some(FURTHEST), Some(f64::INFINITY)] {
        let receipt = with(within(furthest));
        let bytes = receipt.encode().unwrap();
        assert!(starts(&bytes, 4));
        assert_eq!(Receipt::decode(&bytes), Ok(receipt));
        assert!((0..bytes.len()).all(|len| Receipt::decode(&bytes[..len]).is_err()));
        let mut damaged = bytes.clone();
        for (at, bit) in (0..bytes.len()).flat_map(|at| (0..8).map(move |bit| (at, bit))) {
            damaged[at] ^= 1 << bit;
            assert!(Receipt::decode(&damaged).is_err(), "{at} {bit}");
            damaged[at] ^= 1 << bit;
        }
    }
    let not_a_number = with(within(Some(f64::NAN)));
    assert_eq!(not_a_number.encode(), Err(Error::Invalid));
    // Up to v0.8 it had a format of its own. Whole, but in the other one:
    for (verdict, own, other) in [
        (within(None), 3, 2),
        (Verdict::Accepted, 2, 3),
        (Verdict::Rejected, 2, 3),
        (Verdict::Insufficient("too little".into()), 2, 3),
    ] {
        let receipt = Receipt {
            causes: 1,
            span: None,
            rules: None,
            ..with(verdict)
        };
        let bytes = receipt.encode().unwrap();
        assert_eq!(Receipt::decode(&bytes), Ok(receipt));
        let mut content = bytes[..bytes.len() - pin(&[]).len()].to_vec();
        assert_eq!(sealed(&content), bytes);
        assert!(starts(&content, own));
        let digit = 8 + magic(own).len() - 1;
        content[digit] = magic(other).as_bytes()[digit - 8];
        assert_eq!(Receipt::decode(&sealed(&content)), Err(Error::Invalid));
    }
}
