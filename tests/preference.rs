#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Replacements that are not the same, and that the consumer prefers.
use knotrail::{
    compute::{Call, Operations, Options, Refusal as Stopped},
    ordered2::*,
    pin,
    substitution::*,
    Error, Id, Pin,
};
use std::{collections::BTreeSet, path::Path};

const MAIN: &str = "main";
const HISTORY: usize = 100;
const GIVEN: Id = 1;
const PART: Id = 2;
const READER: Id = 3;
mod cell {
    pub const SUM: &str = "Sum";
    /// The sum, rounded down to tens.
    pub const ROUGH: &str = "Rough";
}
struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/preference/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let read: i64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let sum = read + call.observed.copied().unwrap_or(0);
        Ok(match call.node.record.label {
            cell::ROUGH => sum / 10 * 10,
            _ => sum,
        })
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn row(owner: Id, target: Id) -> Edit {
    let read = EdgeDecl {
        id: owner + 10,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("Reads", 1, &[]).unwrap(),
    };
    Edit::SetRow(owner, vec![read])
}
fn stored() -> (Repository, Pin) {
    let mut db = Repository::create(Path::new(":memory:"), Durability::Device).unwrap();
    let edits = [
        node(GIVEN, cell::SUM),
        node(PART, cell::SUM),
        node(READER, cell::SUM),
        row(PART, GIVEN),
        row(READER, PART),
    ];
    let first = commit(&Store::new(), &[], &edits).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    (db, root)
}
fn panel() -> Panel<Sheet, fn() -> Sheet> {
    Panel {
        operations: || Sheet,
        options: Options::DEFAULT,
        observations: vec![vec![(GIVEN, 47)]],
        from: 0,
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed: 1,
    }
}
/// Prefers whatever takes less effort, by an invented measure of it, and else
/// asks the panel.
struct Cheaper(Panel<Sheet, fn() -> Sheet>);
impl Contract for Cheaper {
    type Evidence = (Behaviour, u64);
    type Error = Stopped<()>;
    fn version(&self) -> Pin {
        pin(&[b"cheaper 3", &self.0.version()[..]].concat())
    }
    fn span(&self) -> Span {
        self.0.span()
    }
    fn observe(&self, version: &mut Version<'_>) -> Result<Self::Evidence, Self::Error> {
        let mut effort = 0;
        for id in &version.part.region {
            let is_rough = version.graph.get(*id)?.record.label == cell::ROUGH;
            effort += if is_rough { 1 } else { 8 };
        }
        Ok((self.0.observe(version)?, effort))
    }
    fn judge(&self, original: &Self::Evidence, candidate: &Self::Evidence) -> Verdict {
        if candidate.1 < original.1 {
            return preferred(original.1, candidate.1);
        }
        self.0.judge(&original.0, &candidate.0)
    }
    fn encode(&self, evidence: &Self::Evidence) -> Vec<u8> {
        let (behaviour, effort) = evidence;
        [&effort.to_le_bytes()[..], &self.0.encode(behaviour)].concat()
    }
}
fn preferred(original: u64, candidate: u64) -> Verdict {
    Verdict::Preferred {
        objective: Objective {
            name: "less effort".into(),
            version: 3,
        },
        original: original.to_string(),
        candidate: candidate.to_string(),
    }
}
#[test]
fn a_preferred_replacement_is_published_as_what_it_is() {
    let (mut db, root) = stored();
    let region = [PART].into();
    let edits = [node(PART, cell::ROUGH)];
    let proposal = Proposal {
        original: root,
        region: &region,
        edits: &edits,
    };
    let mut store = db.load(Verify::Now).unwrap();

    // The contracts of the crate see a difference and never a preference.
    let strict = trial(&mut store, proposal, &panel()).unwrap();
    assert_eq!(*strict.verdict(), Verdict::Rejected);
    let anything = Tolerant {
        panel: panel(),
        terms: Terms {
            name: "anything".into(),
            version: 1,
        },
        agree: |_: &i64, _: &i64| Agreement {
            is_within: true,
            difference: None,
        },
    };
    let lax = trial(&mut store, proposal, &anything).unwrap();
    assert!(matches!(lax.verdict(), Verdict::Within { .. }));

    let contract = Cheaper(panel());
    let done = substitute(&mut db, MAIN, proposal, &contract).unwrap();
    assert_eq!(*done.verdict(), preferred(8, 1));
    let made = done.receipt.candidate;
    assert_eq!(db.head(MAIN).unwrap(), Some(made));
    let kept = receipts(&db, made).unwrap().remove(0);
    assert_eq!(kept, done.receipt);

    // Asked again, now and after a later edit, it is still a preference.
    let mut store = db.load(Verify::Now).unwrap();
    let again = requalify(&mut store, &kept, &contract).unwrap();
    assert_eq!(*again.trial.verdict(), preferred(8, 1));
    assert_eq!(again.is_reproduced, Some(true));
    let later = [node(4, cell::SUM), row(4, PART)];
    let later = commit(&store, &[made], &later).unwrap();
    db.publish(MAIN, &later, &[]).unwrap();
    let tip = later.admit(&mut store).unwrap();
    let asked = requalify_at(&mut store, &kept, tip, HISTORY, &contract).unwrap();
    assert_eq!(asked.check.verdict, preferred(8, 1));
    asked.check.keep(&mut db).unwrap();
    assert_eq!(checks(&db, &kept).unwrap(), [asked.check]);

    // Without a preference the same contract publishes nothing.
    let back = Proposal {
        original: tip,
        region: &region,
        edits: &[node(PART, cell::SUM)],
    };
    let refused = substitute(&mut db, MAIN, back, &contract).unwrap();
    assert_eq!(*refused.verdict(), Verdict::Rejected);
    assert_eq!(db.head(MAIN).unwrap(), Some(tip));
}
/// The bytes with the digest that belongs to them.
fn sealed(content: &[u8]) -> Vec<u8> {
    [content, &pin(content)].concat()
}
/// No other length and no change of one bit is read. With a digest that was made
/// to fit the change, whatever is read still has the same kind of verdict.
fn stays<T>(bytes: &[u8], decode: impl Fn(&[u8]) -> Result<T, Error>, verdict: fn(&T) -> &Verdict) {
    assert!((0..bytes.len()).all(|len| decode(&bytes[..len]).is_err()));
    let (content, digest) = bytes.split_at(bytes.len() - pin(&[]).len());
    let mut damaged = content.to_vec();
    for (at, bit) in (0..content.len()).flat_map(|at| (0..8).map(move |bit| (at, bit))) {
        damaged[at] ^= 1 << bit;
        assert!(decode(&[&damaged[..], digest].concat()).is_err());
        if let Ok(read) = decode(&sealed(&damaged)) {
            let found = verdict(&read);
            assert!(matches!(found, Verdict::Preferred { .. }), "{found}");
        }
        damaged[at] ^= 1 << bit;
    }
}
#[test]
fn stored_it_never_passes_for_another_verdict() {
    let (mut db, root) = stored();
    let proposal = Proposal {
        original: root,
        region: &[PART].into(),
        edits: &[node(PART, cell::ROUGH)],
    };
    let done = substitute(&mut db, MAIN, proposal, &Cheaper(panel())).unwrap();
    let receipt = done.receipt;
    assert_eq!(
        receipt.verdict.to_string(),
        r#"not the same, preferred by "less effort", version 3: "1" over "8""#
    );
    let bytes = receipt.encode().unwrap();
    assert_eq!(Receipt::decode(&bytes).as_ref(), Ok(&receipt));
    stays(&bytes, Receipt::decode, |receipt| &receipt.verdict);
    let check = Check {
        receipt: receipt.identity().unwrap(),
        commit: receipt.candidate,
        without: root,
        contract: receipt.contract,
        span: receipt.span.clone(),
        before: receipt.before.clone(),
        after: receipt.after.clone(),
        verdict: receipt.verdict.clone(),
    };
    let checked = check.encode().unwrap();
    assert_eq!(Check::decode(&checked).as_ref(), Ok(&check));
    stays(&checked, Check::decode, |check| &check.verdict);

    // The formats of v0.8 have no such verdict, under any of their numbers.
    let with_format = |bytes: &[u8], lead: &str, format: u8| {
        let mut content = bytes[..bytes.len() - pin(&[]).len()].to_vec();
        assert!(content[8..].starts_with(lead.as_bytes()));
        content[8 + lead.len()] = format;
        content
    };
    for format in *b"123" {
        let content = with_format(&bytes, "knotrail.substitution.receipt.", format);
        assert!(Receipt::decode(&content).is_err());
        assert!(Receipt::decode(&sealed(&content)).is_err());
    }
    let content = with_format(&checked, "knotrail.substitution.check.", b'1');
    assert!(Check::decode(&sealed(&content)).is_err());
    let older = Check {
        span: None,
        ..check
    };
    assert_eq!(older.encode(), Err(Error::Invalid));
    // Each format has all that belongs to it.
    for (causes, span) in [(1, None), (1, receipt.span.clone()), (2, None)] {
        let mixed = Receipt {
            causes,
            span,
            ..receipt.clone()
        };
        assert_eq!(mixed.encode(), Err(Error::Invalid));
    }
    let unknown = Receipt {
        causes: 3,
        ..receipt
    };
    assert_eq!(unknown.encode(), Err(Error::Unsupported));
}
