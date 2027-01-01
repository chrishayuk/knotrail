#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a finding does does not depend on the place that it names. With a limit on the ticks
//! that are held, verifying can name another first difference than without: a tick from before
//! the checkpoint that it starts from is made again, and not taken from there.
#[path = "learning/chooses.rs"]
mod chooses;
#[allow(dead_code)]
mod learning;
#[path = "random/xorshift_high.rs"]
mod random;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use chooses::Chooses;
use knotrail::{compute::*, ordered2::*, Id, Pin};
use learning::{base, Blown, Toy, LEARNED, LIMITS};
use random::Random;
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc,
};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;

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
fn mixed(seed: u64) -> u64 {
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}
/// Adds something to the result of one occurrence, as nobody should.
/// While it is repaired it does not.
struct Broken {
    ops: Chooses,
    at: Option<Id>,
    is_repaired: Arc<AtomicBool>,
    chooses: bool,
}
impl Broken {
    /// The seed says what they learn, and every other one chooses what it reads.
    fn new(seed: u64, at: Option<Id>) -> Self {
        let values = [0, u64::MAX, mixed(seed)][seed as usize % 3];
        let toy = Toy {
            values,
            ..Toy::default()
        };
        Self {
            ops: Chooses(toy, 0.0),
            at,
            is_repaired: Arc::default(),
            chooses: seed.is_multiple_of(2),
        }
    }
}
impl Operations for Broken {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        self.ops.version()
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.ops.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        self.ops.dependence(edge, node)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.ops.identity(value)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        self.chooses && self.ops.is_candidate(edge)
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, Blown> {
        match self.chooses {
            true => self.ops.select(call),
            false => Ok(vec![]),
        }
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        self.ops.waits(call)
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.ops.accepts_pending(edge)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        let id = call.node.id;
        let is_wrong = self.at == Some(id) && !self.is_repaired.load(Relaxed);
        let more = if is_wrong { 0.5 } else { 0.0 };
        Ok(self.ops.run(call)? + more)
    }
}
impl Evolve for Broken {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.ops.is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.ops.edits(node, value)
    }
}
fn commits(e: &Evolution<Broken>) -> Vec<Pin> {
    let session = e.session();
    let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ran.chain([session.revision()]).collect()
}
struct Desk {
    _scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
impl Desk {
    fn new() -> (Self, Pin) {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &base(0.0)).unwrap();
        repo.publish("one", &first, &[]).unwrap();
        let first = first.admit(&mut store).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let desk = Self {
            _scratch: scratch,
            repo,
            store,
            sessions,
        };
        (desk, first)
    }
    fn save(&mut self, e: &mut Evolution<Broken>) {
        let saved = self.sessions.save_evolution(&mut self.repo, NAME, e);
        saved.unwrap();
    }
    /// Returns the entry of a new checkpoint.
    fn mark(&mut self, e: &mut Evolution<Broken>) -> u64 {
        self.save(e);
        let made = e.checkpoint(&self.store, &Bits).unwrap();
        let sessions = self.sessions.clone();
        let saved = sessions.save_evolution_checkpoint(&mut self.repo, NAME, e, &made);
        saved.unwrap();
        let log = sessions.log(&self.repo, NAME).unwrap().unwrap();
        log.entries().last().unwrap().number()
    }
    fn verify(&self, entry: u64, ops: Broken, held_ticks: u64) -> Receipt {
        let log = self.sessions.log(&self.repo, NAME).unwrap().unwrap();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let options = Options {
            held_ticks,
            ..LIMITS
        };
        let free = Budget::UNLIMITED;
        let made = log.verify_evolution(entry, ops, &Bits, &mut store, options, free);
        made.unwrap()
    }
}
#[derive(Debug, Default)]
struct Met {
    found: u64,
    /// The one with a limit names another place, and one at a later tick.
    elsewhere: u64,
    later: u64,
    /// The one with a limit finds something and the other one nothing.
    stricter: u64,
}
/// Learn with a broken operation, and verify the second checkpoint from the first one with a
/// limit and without. The first one is made by the operation while it is broken or while it
/// is repaired, and confirmed by the same.
fn verified(seed: u64, held_ticks: u64, is_start_broken: bool, met: &mut Met) {
    let mut random = Random(mixed(seed) ^ held_ticks);
    let mut next = |most: u64| random.draw() % most;
    let broken = match next(2) {
        0 => LEARNED + 4 + 3 * next(2),
        _ => 1 + next(8),
    };
    let (mut desk, first) = Desk::new();
    let graph = Graph::open(&desk.store, first).unwrap();
    let [mut wrong, mut right] = [Some(broken), None]
        .map(|at| Evolution::new(Broken::new(seed, at), &graph, LIMITS).unwrap());
    let is_repaired = wrong.session().operations().is_repaired.clone();
    is_repaired.store(!is_start_broken, Relaxed);
    let mut beside = desk.repo.load(Verify::OnRead).unwrap();
    let mut start = 0;
    for number in 0..20 {
        let told = [(1, next(24) as f64 / 8.0), (2, next(24) as f64 / 8.0)];
        wrong.observe(&mut desk.store, told).unwrap();
        right.observe(&mut beside, told).unwrap();
        if number == 11 {
            start = desk.mark(&mut wrong);
            let same = Broken::new(seed, is_start_broken.then_some(broken));
            let receipt = desk.verify(start, same, u64::MAX);
            assert_eq!(wrong.admit(&receipt), Ok(true));
            desk.save(&mut wrong);
            is_repaired.store(false, Relaxed);
        }
    }
    let entry = desk.mark(&mut wrong);
    let [limited, free] =
        [held_ticks, u64::MAX].map(|held| desk.verify(entry, Broken::new(seed, None), held));
    assert_eq!([limited.from, free.from], [start; 2]);
    // A limit makes more of it again, so it can find what the other one takes for granted.
    if limited.finding.is_none() {
        assert_eq!(free.finding, None);
    }
    met.stricter += u64::from(limited.finding.is_some() && free.finding.is_none());
    let place = |receipt: &Receipt| match receipt.finding {
        Some(Finding::OtherCommit { tick, .. } | Finding::Result { tick, .. }) => Some(tick),
        _ => None,
    };
    if limited.finding.is_none() {
        return;
    }
    met.found += 1;
    met.elsewhere += u64::from(limited.finding != free.finding);
    met.later += u64::from(free.finding.is_some() && place(&limited) > place(&free));
    assert_eq!(wrong.admit(&limited), Ok(true));
    desk.save(&mut wrong);

    let mut store = desk.repo.load(Verify::OnRead).unwrap();
    let (ops, sessions) = (Broken::new(seed, None), desk.sessions.clone());
    let options = Options {
        held_ticks,
        ..LIMITS
    };
    let e = sessions.open_evolution(&desk.repo, NAME, ops, &mut store, options);
    let mut e = e.unwrap().unwrap();
    assert_eq!(e.trust(), Trust::Doubtful);
    while !e.learn_again(&mut store).unwrap().is_complete() {}
    desk.save(&mut e);
    assert_eq!(e.trust(), Trust::Unquestioned);
    let case = format!("seed {seed}, held {held_ticks}, {is_start_broken}");
    assert_eq!(commits(&e), commits(&right), "{case}");
}
fn all(is_start_broken: bool) -> Met {
    let mut met = Met::default();
    for seed in 1..=60 {
        for held_ticks in [1, 2, 3, 7] {
            verified(seed, held_ticks, is_start_broken, &mut met);
        }
    }
    println!("{is_start_broken}: {met:?}");
    met
}
/// The operation was broken from the start and confirmed its own first checkpoint. Whatever
/// difference verifying names after the repair, all graphs are learned again from the first
/// tick, and are those of an evolution that was never wrong.
#[test]
fn learning_again_does_not_rely_on_the_place_of_a_finding() {
    let met = all(true);
    assert!(met.found > 100 && met.elsewhere > 0, "{met:?}");
    assert!(met.stricter > 0, "{met:?}");
}
/// What verifying starts from was made by the same operations, so it makes no difference
/// whether it takes an earlier result from there or makes it again.
#[test]
fn from_a_right_checkpoint_a_limit_names_the_same_place() {
    let met = all(false);
    assert!(met.found > 100, "{met:?}");
    assert_eq!((met.elsewhere, met.stricter), (0, 0), "{met:?}");
}
