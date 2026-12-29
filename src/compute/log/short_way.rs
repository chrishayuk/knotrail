//! Verifying what learned without its earlier ticks finds what it finds with them, or says
//! that it needs them.
use super::{remake::Verified, Checkpoint, Finding, Log, Receipt, Unmade};
use crate::{
    compute::{
        session::known::MISSES_DELAYS, Budget, Call, Codec, Dependence, Evolution, Evolve, Measure,
        Operations, Options, Refusal, Resource, Topic, Wait,
    },
    ordered2::{compact, Edit, Graph, Occurrence, Outgoing, Store, Value, Verify},
    Error, Id, Pin,
};
use learning::{base, build, Blown, Toy, LEARNED, LIMITS, READER};
use random::Random;
use std::collections::{BTreeMap, BTreeSet};

#[path = "../../../tests/learning/mod.rs"]
#[allow(dead_code)]
pub(in crate::compute) mod learning;
#[path = "../../../tests/random/xorshift_high.rs"]
mod random;

const HISTORIES: u64 = 150;
const STEPS: usize = 40;
const LINEAGE: Pin = [7; 32];
/// So that something is refused now and then.
const TOO_MUCH: f64 = 24.0;
/// Reads what it finds under a topic, wherever learning puts it.
const FINDS: Id = 8;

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
/// Learns like [`Toy`], and some occurrences look for others under a topic.
struct Finder {
    toy: Toy,
    /// Adds something to the result of this one, as nobody should.
    wrong: Option<Id>,
    /// No result may be as large as this.
    most: f64,
    /// Whether some uses are read only if the others say so, and learned occurrences wait now
    /// and then. A choice can reach behind what a limit holds.
    chooses: bool,
}
fn is_chosen(edge: Id) -> bool {
    edge % 3 == 1
}
/// Which operations a history has.
#[derive(Clone, Copy)]
struct Kind {
    values: u64,
    chooses: bool,
}
fn topic(id: Id) -> Topic {
    Topic::new("parity", &[(id % 2) as u8])
}
impl Finder {
    /// Refuses nothing. One occurrence counts ticks.
    #[cfg(feature = "sqlite")]
    fn patient() -> Self {
        Self {
            most: f64::INFINITY,
            ..Self::new(
                Kind {
                    values: 0,
                    chooses: false,
                },
                None,
            )
        }
    }
    fn new(kind: Kind, wrong: Option<Id>) -> Self {
        let toy = Toy {
            values: kind.values,
            ..Toy::default()
        };
        Self {
            toy,
            wrong,
            most: TOO_MUCH,
            chooses: kind.chooses,
        }
    }
}
impl Operations for Finder {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [6; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.toy.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        self.toy.dependence(edge, node)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.toy.identity(value)
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        let is_learned = node.id >= LEARNED;
        is_learned.then(|| topic(node.id)).into_iter().collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        // Those that are learned too: a use with a longer delay reaches one of them at a tick
        // before the checkpoint, and then it is made again there.
        let is_finder = [FINDS, READER].contains(&node.id) || node.id >= LEARNED;
        is_finder.then(|| topic(node.id / 2)).into_iter().collect()
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        self.chooses && is_chosen(edge.id)
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let pick = (sum.abs() * 8.0) as u64;
        let ids = call.inputs.iter().map(|input| input.edge.id);
        let is_picked = |id: &Id| is_chosen(*id) && (pick + id / 10).is_multiple_of(2);
        Ok(ids.filter(is_picked).collect())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let is_early = self.chooses && call.node.id >= LEARNED;
        let waits = is_early && (sum.abs() * 8.0) as u64 % 5 == 1;
        Ok(waits.then_some(Wait::Observation).into_iter().collect())
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.chooses && edge.id.is_multiple_of(2)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        let id = call.node.id;
        let found = call.found(&topic(id / 2)).unwrap_or_default();
        let found = found.iter().map(|node| match node.record.get("bias") {
            Some(Value::Float(bias)) => bias * 0.0625,
            _ => 0.0,
        });
        let found: f64 = found.sum();
        let wrong = if self.wrong == Some(id) { 0.5 } else { 0.0 };
        let sum = self.toy.run(call)? + found + wrong;
        // Refuses the same inputs each time, whoever asks.
        match sum.abs() < self.most {
            true => Ok(sum),
            false => Err(Blown),
        }
    }
}
impl Evolve for Finder {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.toy.is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.toy.edits(node, value)
    }
}
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
    fn number(&mut self) -> f64 {
        self.next(24) as f64 / 8.0
    }
}
#[derive(Debug, Default)]
struct Met {
    /// Verified without the earlier ticks, and how many began behind a first one.
    short: usize,
    later: usize,
    /// It needed them.
    lacked: usize,
    findings: usize,
    refused: usize,
    /// Out of budget.
    spent: usize,
    /// A commit was not in the store.
    gone: usize,
    /// By how many ticks were held: how many were confirmed without the earlier ticks from
    /// behind a first checkpoint, and how many needed them.
    held: BTreeMap<(bool, u64), [usize; 2]>,
    /// Verified from a later checkpoint than a store without what the first attempt learned
    /// allows.
    later_start: usize,
    /// The short way found something or refused, and the other one did not.
    false_alarms: usize,
}
/// How many ticks keep their results.
const HELD: [u64; 5] = [1, 2, 3, 7, u64::MAX];
fn commits(e: &Evolution<Finder>) -> BTreeSet<Pin> {
    let session = e.session();
    let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ran.chain([session.revision()]).collect()
}
fn store_with(store: &Store<'_>, pins: &BTreeSet<Pin>) -> Store<'static> {
    let mut fresh = Store::new();
    for pin in pins {
        let packed = compact(store, &[*pin], 1 << 20).unwrap();
        let (bytes, pin) = (packed.bytes().to_vec(), packed.pin());
        fresh.attach(bytes, pin, Verify::Now).unwrap();
    }
    fresh
}
fn save(log: &mut Log, e: &mut Evolution<Finder>) {
    let saved = log.add(&Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
}
type Made = Result<Receipt, Unmade<Blown>>;
struct Asked<'a> {
    log: &'a Log,
    entry: u64,
    store: &'a Store<'a>,
    there: &'a BTreeSet<Pin>,
    kind: Kind,
    held_ticks: u64,
}
impl Asked<'_> {
    fn options(&self) -> Options {
        Options {
            held_ticks: self.held_ticks,
            ..LIMITS
        }
    }
    /// None if it needs what it does not know.
    fn made(&self, wrong: Option<Id>, budget: &Budget, is_short: bool) -> Option<Made> {
        let mut store = store_with(self.store, self.there);
        let (ops, how) = (
            Finder::new(self.kind, wrong),
            (self.options(), budget.clone()),
        );
        let done = (self.log).verified(self.entry, ops, &Bits, &mut store, how, is_short);
        match done {
            Ok(Verified::Done(made)) => Some(made),
            Ok(Verified::LacksPast) => None,
            Err(why) => Some(Err(why)),
        }
    }
    fn whole(&self, wrong: Option<Id>, budget: &Budget) -> Made {
        let mut store = store_with(self.store, self.there);
        let (ops, budget) = (Finder::new(self.kind, wrong), budget.clone());
        (self.log).verify_evolution(self.entry, ops, &Bits, &mut store, self.options(), budget)
    }
    /// What verifying says is what the way over all ticks says. Only the start can be a later
    /// one: if a commit is not in the store, the first attempt can learn it again and leave it
    /// there, and the second one goes on from it.
    fn assert_same(&self, whole: Made, long: &Made, met: &mut Met) {
        let (Ok(whole), Ok(long)) = (&whole, long) else {
            return assert_eq!(&whole, long, "held {}", self.held_ticks);
        };
        let from = whole.from;
        assert!(from >= long.from, "{whole:?} {long:?}");
        met.later_start += usize::from(from > long.from);
        let long = Receipt {
            from,
            ..long.clone()
        };
        assert_eq!(*whole, long, "held {}", self.held_ticks);
    }
    fn compare(&self, wrong: Option<Id>, met: &mut Met) {
        let all = Budget::UNLIMITED;
        let long = self.made(wrong, &all, false).unwrap();
        self.assert_same(self.whole(wrong, &all), &long, met);
        let free = Asked {
            held_ticks: u64::MAX,
            ..*self
        };
        let free = free.made(wrong, &all, false).unwrap();
        let is_clean = |made: &Made| made.as_ref().is_ok_and(|receipt| receipt.finding.is_none());
        // Operations that are right get the same under every limit. With wrong ones a limit can
        // find a difference where there is none without it, see `tests/finding_place.rs`. It
        // must not confirm more.
        match wrong {
            None => assert_eq!(long, free, "held {}", self.held_ticks),
            Some(_) => assert!(
                !is_clean(&long) || is_clean(&free),
                "held {}",
                self.held_ticks
            ),
        }
        let short = self.made(wrong, &all, true);
        if MISSES_DELAYS.get() {
            // It confirms nothing that the other one does not. What else it says can be wrong,
            // and `whole` above did not say it.
            if let Some(short) = &short {
                assert!(
                    !is_clean(short) || *short == long,
                    "held {}",
                    self.held_ticks
                );
                met.false_alarms += usize::from(!is_clean(short) && is_clean(&long));
            }
            return;
        }
        match short {
            None => {
                met.lacked += 1;
                met.held
                    .entry((self.kind.chooses, self.held_ticks))
                    .or_default()[1] += 1;
            }
            Some(short) => {
                assert_eq!(short, long, "held {}", self.held_ticks);
                met.short += 1;
                let is_later = |made: &Receipt| made.from > 0 && made.finding.is_none();
                let is_confirmed = short.as_ref().is_ok_and(is_later);
                met.held
                    .entry((self.kind.chooses, self.held_ticks))
                    .or_default()[0] += usize::from(is_confirmed);
                met.later += usize::from(short.is_ok_and(|receipt| receipt.from > 0));
            }
        }
        match &long {
            Ok(receipt) => met.findings += usize::from(receipt.finding.is_some()),
            Err(_) => met.refused += 1,
        }
    }
    /// With less, it is refused or finds the same.
    fn within(&self, operations: u64, met: &mut Met) {
        let mut budget = Budget::UNLIMITED;
        budget.physical.operations = operations;
        let all = self.made(None, &Budget::UNLIMITED, false).unwrap();
        match self.whole(None, &budget) {
            Err(Unmade::Refused { refusal, .. }) => {
                assert!(format!("{refusal:?}").starts_with("Budget"), "{refusal:?}");
                met.spent += 1;
            }
            made => self.assert_same(made, &all, met),
        }
    }
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let values = match seed % 3 {
        0 => 0,
        1 => u64::MAX,
        _ => seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    };
    let kind = Kind {
        values,
        chooses: seed.is_multiple_of(2),
    };
    let mut store = Store::new();
    let bases = [0.0, 0.25].map(|extra| build(&mut store, &[], &base(extra)));
    let first = Graph::open(&store, bases[0]).unwrap();
    let options = Options { ..LIMITS };
    let mut e = Evolution::new(Finder::new(kind, None), &first, options).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "finder", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    for _ in 0..STEPS {
        let ticks = e.session().ticks();
        if ticks > 0 && r.next(4) == 0 {
            save(&mut log, &mut e);
            let checkpoint = e.checkpoint(&store, &Bits).unwrap();
            save(&mut log, &mut e);
            let bytes = checkpoint.as_bytes().to_vec();
            let read = Checkpoint::read(bytes, checkpoint.digest()).unwrap();
            log.attach(read).unwrap();
            let entry = log.entries().last().unwrap().number();
            let mut there = commits(&e);
            there.extend(bases);
            let asked = Asked {
                log: &log,
                entry,
                store: &store,
                there: &there,
                kind,
                held_ticks: HELD[r.next(5) as usize],
            };
            asked.compare(None, met);
            let wrong = match r.next(3) {
                0 => LEARNED + 4 + 3 * r.next(2),
                _ => 1 + r.next(8),
            };
            asked.compare(Some(wrong), met);
            asked.within(r.next(80), met);
            // An early graph can be gone. Then it starts from an earlier checkpoint.
            let gone = e.session().revision_at(r.next(ticks)).unwrap();
            if !bases.contains(&gone) {
                let there = there.iter().copied().filter(|pin| *pin != gone).collect();
                let asked = Asked {
                    there: &there,
                    ..asked
                };
                asked.compare(None, met);
                met.gone += 1;
            }
            let receipt = asked_receipt(&log, entry, &store, &there, kind);
            if r.next(4) > 0 {
                e.admit(&receipt).unwrap();
                save(&mut log, &mut e);
            }
        }
        let tick = r.next(ticks + 1);
        let node = match r.next(4) {
            0 => LEARNED + r.next(9),
            _ => 1 + r.next(8),
        };
        // What is refused leaves no entry, so it is as if nobody had asked.
        let _ = match r.next(24) {
            0..=16 => e.observe(&mut store, [(1, r.number()), (2, r.number())]),
            17..=19 => e.intervene(&mut store, tick, node, Some(r.number())),
            20 => e.withdraw(&mut store, tick, 1 + r.next(2)),
            21 | 22 => e.reinstate(&mut store, tick, 1 + r.next(2)),
            _ => e.rebase(&mut store, bases[r.next(2) as usize]),
        };
    }
}
fn asked_receipt(
    log: &Log,
    entry: u64,
    store: &Store<'_>,
    there: &BTreeSet<Pin>,
    kind: Kind,
) -> Receipt {
    let mut store = store_with(store, there);
    let (ops, budget) = (Finder::new(kind, None), Budget::UNLIMITED);
    let made = log.verify_evolution(entry, ops, &Bits, &mut store, LIMITS, budget);
    made.unwrap()
}
#[test]
fn without_the_past_it_finds_the_same_or_says_that_it_needs_it() {
    let mut met = Met::default();
    // In the last one the first attempt learns a missing commit again, and the second one starts
    // from a later checkpoint for it.
    for seed in (1..=HISTORIES).chain([602]) {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.later_start > 0, "{met:?}");
    assert!(met.later > 200 && met.lacked > 50, "{met:?}");
    assert!(met.findings > 100 && met.gone > 100, "{met:?}");
    assert!(met.spent > 50, "{met:?}");
    // The other way would find the same, so nobody would notice if this one never did.
    for chooses in [false, true] {
        let short = |held| {
            met.held
                .get(&(chooses, held))
                .map_or(0, |[short, _]| *short)
        };
        assert!(HELD.into_iter().all(|held| short(held) > 30), "{met:?}");
    }
}
/// Whatever a fault in the short way makes of it, only that there is no difference, and that the
/// caller stopped it, are taken from it. The histories below reach the findings and no refusal.
#[test]
fn only_a_confirmation_and_a_stop_count_without_the_past() {
    let receipt = |finding| Receipt {
        entry: 3,
        checkpoint: [1; 32],
        from: 2,
        finding,
        methods: None,
        by: String::new(),
    };
    let refused = |refusal| Err(Unmade::Refused { entry: 3, refusal });
    let found = Some(Finding::Result { tick: 1, node: 2 });
    let count: [fn(Receipt) -> Made; 2] = [Ok, |_| {
        Err(Unmade::Refused {
            entry: 3,
            refusal: Refusal::Stopped,
        })
    }];
    for made in count {
        let [one, same] = [(); 2].map(|()| made(receipt(None)));
        assert_eq!(Verified::Done(one).counts(), Some(same));
    }
    let do_not: [Made; 6] = [
        Ok(receipt(found)),
        refused(Error::Missing.into()),
        refused(Error::Unread.into()),
        refused(Refusal::Limit),
        refused(Refusal::Budget(Measure::Physical, Resource::Operations)),
        Err(Unmade::OtherMethods { entry: 3 }),
    ];
    for made in do_not {
        let case = format!("{made:?}");
        assert_eq!(Verified::Done(made).counts(), None, "{case}");
    }
    assert_eq!(Verified::<Blown>::LacksPast.counts(), None);
}
/// A fault in the delays that the short way starts with makes it find differences that are not
/// there. None of them comes out.
#[test]
fn no_false_alarm_of_the_short_way_comes_out() {
    MISSES_DELAYS.set(true);
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    MISSES_DELAYS.set(false);
    println!("{met:?}");
    assert!(met.false_alarms > 10, "{met:?}");
}
/// What counts the objects that are read.
#[cfg(feature = "sqlite")]
mod past {
    use super::*;
    use crate::ordered2::{
        outside::{Outside, Source},
        store::Objects,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc,
    };

    /// Reads from another store, and counts.
    struct Counted(Store<'static>, Arc<AtomicUsize>);
    impl Source for Counted {
        fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
            Ok(self.0.find(id)?.map(<[u8]>::len))
        }
        fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
            self.1.fetch_add(1, Relaxed);
            Ok(self.0.find(id)?.map(<[u8]>::to_vec))
        }
        fn size(&self) -> (usize, usize) {
            self.0.size()
        }
        fn hold_directories(&self, _: Option<usize>) {}
    }
    /// Objects that are read to verify the second of two checkpoints, which are ten ticks apart.
    fn reads_after(ticks: u64) -> [usize; 2] {
        let mut store = Store::new();
        let base = build(&mut store, &[], &base(0.0));
        let first = Graph::open(&store, base).unwrap();
        let mut e = Evolution::new(Finder::patient(), &first, LIMITS).unwrap();
        let (mut log, saved) = Log::of(LINEAGE, "finder", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        let mut entry = 0;
        for tick in 0..ticks {
            let value = (tick % 5) as f64 * 0.125;
            e.observe(&mut store, [(1, value), (2, value)]).unwrap();
            if [ticks - 11, ticks - 1].contains(&tick) {
                save(&mut log, &mut e);
                let checkpoint = e.checkpoint(&store, &Bits).unwrap();
                save(&mut log, &mut e);
                log.attach(checkpoint).unwrap();
                entry = log.entries().last().unwrap().number();
                if tick < ticks - 1 {
                    let there = commits(&e);
                    let mut there = store_with(&store, &there);
                    let (ops, all) = (Finder::patient(), Budget::UNLIMITED);
                    let made = log.verify_evolution(entry, ops, &Bits, &mut there, LIMITS, all);
                    let receipt = made.unwrap();
                    e.admit(&receipt).unwrap();
                    save(&mut log, &mut e);
                }
            }
        }
        [true, false].map(|is_short| {
            let (reads, mut lent) = (Arc::new(AtomicUsize::new(0)), Store::new());
            let all = Counted(store_with(&store, &commits(&e)), reads.clone());
            lent.read_from(Outside::new(all));
            let (ops, how) = (Finder::patient(), (LIMITS, Budget::UNLIMITED));
            let made = log.verified(entry, ops, &Bits, &mut lent, how, is_short);
            let Ok(Verified::Done(Ok(receipt))) = made else {
                panic!("not made in this way: {is_short}");
            };
            assert!(receipt.finding.is_none() && receipt.from > 0);
            reads.load(Relaxed)
        })
    }
    /// **What verifying reads does not grow with the ticks before the checkpoint that it starts
    /// from.** Going over all of them did.
    #[test]
    fn a_long_past_is_not_read() {
        let ([short, long], [short_later, long_later]) = (reads_after(60), reads_after(600));
        println!("{short} and {long}, then {short_later} and {long_later}");
        assert!(short_later <= short + short / 4, "{short} {short_later}");
        assert!(long_later > 3 * long, "{long} {long_later}");
    }
}
