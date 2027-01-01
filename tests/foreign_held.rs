#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Files in which v0.10.0 saved wrong graphs, because a correction went behind
//! `Options::held_ticks` and operations chose what they read. They are found and mended as
//! `docs/compute.md` says.
//!
//! `tests/data/held-choice-0.10.0.db`, `held-choice-confirmed-0.10.0.db` and
//! `held-choice-three-0.10.0.db` were made by this file in the released v0.10.0:
//! `FILES=... cargo test --all-features --test foreign_held -- --ignored`.
#[path = "learning/chooses.rs"]
mod chooses;
#[allow(dead_code)]
mod learning;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use chooses::Chooses;
use knotrail::{compute::*, ordered2::*, Id, Pin};
use learning::{base, Toy, LIMITS};
use scratch::Scratch;
use std::{env, fs, path::Path, sync::Arc};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
const VALUES: [(f64, f64); 7] = [
    (0.375, 2.75),
    (2.875, 1.625),
    (2.75, 2.375),
    (2.75, 0.375),
    (0.0, 2.875),
    (0.25, 1.75),
    (1.0, 0.125),
];
const LAST: (f64, f64) = (0.5, 0.5);
/// What was withdrawn after all of the first ones.
const WITHDRAWN: (u64, Id) = (3, 1);
/// The first tick whose graph is wrong then.
const WRONG: u64 = 4;

struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
fn ops() -> Chooses {
    Chooses(
        Toy {
            values: u64::MAX,
            ..Toy::default()
        },
        0.0,
    )
}
fn held(held_ticks: u64) -> Options {
    Options {
        held_ticks,
        ..LIMITS
    }
}
fn commits(e: &Evolution<Chooses>) -> Vec<Pin> {
    let session = e.session();
    let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ran.chain([session.revision()]).collect()
}
struct Desk {
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
impl Desk {
    fn create(file: &Path) -> (Self, Evolution<Chooses>) {
        let mut repo = Repository::create(file, Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let e = Evolution::new(ops(), &graph, held(1)).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let desk = Self {
            repo,
            store,
            sessions,
        };
        (desk, e)
    }
    fn open(file: &Path) -> (Self, Evolution<Chooses>) {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        let mut store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let e = sessions.open_evolution(&repo, NAME, ops(), &mut store, held(u64::MAX));
        let e = e.unwrap().unwrap();
        let desk = Self {
            repo,
            store,
            sessions,
        };
        (desk, e)
    }
    fn save(&mut self, e: &mut Evolution<Chooses>) {
        let sessions = self.sessions.clone();
        sessions.save_evolution(&mut self.repo, NAME, e).unwrap();
    }
    /// The entry of a new checkpoint.
    fn checkpoint(&mut self, e: &mut Evolution<Chooses>) -> u64 {
        let made = e.checkpoint(&self.store, &Bits).unwrap();
        let sessions = self.sessions.clone();
        let saved = sessions.save_evolution_checkpoint(&mut self.repo, NAME, e, &made);
        saved.unwrap();
        let log = sessions.log(&self.repo, NAME).unwrap().unwrap();
        log.entries().last().unwrap().number()
    }
    fn verify(&self, entry: u64, held_ticks: u64) -> Receipt {
        let log = self.sessions.log(&self.repo, NAME).unwrap().unwrap();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let (how, all) = (held(held_ticks), Budget::UNLIMITED);
        let made = log.verify_evolution(entry, ops(), &Bits, &mut store, how, all);
        made.unwrap()
    }
}
/// What the evidence leads to.
fn right() -> Vec<Pin> {
    let mut store = Store::new();
    let first = commit(&store, &[], &base(0.0)).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(ops(), &graph, held(u64::MAX)).unwrap();
    for (one, two) in VALUES {
        e.observe(&mut store, [(1, one), (2, two)]).unwrap();
    }
    e.withdraw(&mut store, WITHDRAWN.0, WITHDRAWN.1).unwrap();
    e.observe(&mut store, [(1, LAST.0), (2, LAST.1)]).unwrap();
    commits(&e)
}
/// Which checkpoints a file has. All were verified with the limit, and nothing was found.
#[derive(Clone, Copy, PartialEq)]
enum Made {
    Nothing,
    /// One with the wrong graphs.
    Wrong,
    /// A right one before the correction, a wrong one after it, and one behind that.
    Three,
}
const FILES: [(&str, Made); 3] = [
    ("held-choice-0.10.0.db", Made::Nothing),
    ("held-choice-confirmed-0.10.0.db", Made::Wrong),
    ("held-choice-three-0.10.0.db", Made::Three),
];
#[test]
#[ignore = "makes the files, in v0.10.0"]
fn make() {
    let folder = env::var("FILES").unwrap();
    for (name, made) in FILES {
        let (mut desk, mut e) = Desk::create(&Path::new(&folder).join(name));
        let confirm = |desk: &mut Desk, e: &mut Evolution<Chooses>| {
            let entry = desk.checkpoint(e);
            let receipt = desk.verify(entry, 1);
            assert_eq!(receipt.finding, None);
            assert_eq!(e.admit(&receipt), Ok(true));
        };
        for (tick, (one, two)) in VALUES.into_iter().enumerate() {
            e.observe(&mut desk.store, [(1, one), (2, two)]).unwrap();
            if tick == 1 && made == Made::Three {
                desk.save(&mut e);
                confirm(&mut desk, &mut e);
            }
        }
        desk.save(&mut e);
        e.withdraw(&mut desk.store, WITHDRAWN.0, WITHDRAWN.1)
            .unwrap();
        desk.save(&mut e);
        if made != Made::Nothing {
            confirm(&mut desk, &mut e);
        }
        e.observe(&mut desk.store, [(1, LAST.0), (2, LAST.1)])
            .unwrap();
        desk.save(&mut e);
        if made == Made::Three {
            confirm(&mut desk, &mut e);
            desk.save(&mut e);
        }
        assert_ne!(commits(&e), right());
    }
}
/// A copy of a file, and what was saved in it.
fn copy(name: &str) -> (Scratch, Desk, Evolution<Chooses>) {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name);
    fs::copy(from, &file).unwrap();
    let (desk, e) = Desk::open(&file);
    (scratch, desk, e)
}
#[test]
fn wrong_graphs_of_an_earlier_version_are_found_and_mended() {
    for (name, made) in FILES {
        let (scratch, mut desk, mut e) = copy(name);
        // Nobody notices by opening it.
        assert_ne!(commits(&e), right());
        assert_eq!(e.trust(), Trust::Unquestioned);
        // Somebody works on a graph that it learned.
        let tip = Graph::open(&desk.store, e.session().revision()).unwrap();
        let mut reader = Session::new(ops(), &tip, LIMITS).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save(&mut desk.repo, "reader", &mut reader)
            .unwrap();

        let counts = |standing: &&Standing| standing.has_authority();
        let known = e.session().checkpoints().iter().filter(counts);
        let mut entries: Vec<u64> = known.map(|standing| standing.entry).collect();
        let is_made = [Made::Nothing, Made::Wrong, Made::Three].map(|kind| kind == made);
        let count = [0, 1, 3].into_iter().zip(is_made).find(|(_, is_it)| *is_it);
        assert_eq!(Some(entries.len()), count.map(|(count, _)| count));
        entries.push(desk.checkpoint(&mut e));
        let mut right_ones = 0;
        for entry in entries {
            let receipt = desk.verify(entry, u64::MAX);
            e.admit(&receipt).unwrap();
            desk.save(&mut e);
            if let Some(finding) = receipt.finding {
                let is_at = matches!(finding, Finding::OtherCommit { tick, .. } if tick == WRONG);
                assert!(is_at, "{finding:?}");
                break;
            }
            right_ones += 1;
        }
        assert_eq!(right_ones, usize::from(made == Made::Three));
        assert_eq!(e.trust(), Trust::Doubtful, "{name}: nobody found it");
        let warned = |desk: &Desk| desk.sessions.base_trust(&desk.repo, &reader, 10_000);
        assert!(matches!(warned(&desk), Ok(BaseTrust::Affected(_))));

        while !e.learn_again(&mut desk.store).unwrap().is_complete() {}
        desk.save(&mut e);
        assert_eq!(commits(&e), right());
        assert!(matches!(warned(&desk), Ok(BaseTrust::Wrong(_))));

        drop((desk, e));
        let (_, e) = Desk::open(&scratch.0.join("graph"));
        assert_eq!((commits(&e), e.trust()), (right(), Trust::Unquestioned));
    }
}
/// **Why every checkpoint has to be verified again, the oldest first:** a new one starts from
/// the latest that counts, and so from the wrong graphs.
#[test]
fn a_new_checkpoint_alone_does_not_find_what_was_confirmed() {
    for (name, _) in FILES.into_iter().filter(|(_, made)| *made != Made::Nothing) {
        let (_scratch, mut desk, mut e) = copy(name);
        let entry = desk.checkpoint(&mut e);
        let receipt = desk.verify(entry, u64::MAX);
        assert!(receipt.from > 0 && receipt.finding.is_none());
        assert_ne!(commits(&e), right());
    }
}
