#![cfg(feature = "compute")]
//! What is left when a checkpoint is lost, and what going on from one costs.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;

use knotrail::{compute::*, ordered2::*, Id};
use learning::{base, build, wire, LEARNED, LIMITS, READER};
use logged::{bring_back, seen, Bits, Pupil, LINEAGE, PROMPT, WAITS};
use std::sync::atomic::Ordering::Relaxed;

struct Run {
    store: Store<'static>,
    e: Evolution<Pupil>,
    log: Log,
}
impl Run {
    fn new() -> Self {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        let (log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        Self { store, e, log }
    }
    fn observe(&mut self, ticks: u64) {
        for _ in 0..ticks {
            let value = [1.0, 0.5, 0.375, 0.25][self.e.session().ticks() as usize % 4];
            let values = [(PROMPT, value), (WAITS, 1.0)];
            self.e.observe(&mut self.store, values).unwrap();
        }
    }
    fn save(&mut self) {
        let saved = self.log.add(&Bits, self.e.session()).unwrap();
        self.e.hand_over(saved).unwrap();
    }
    /// Make a checkpoint and save its entry, which is returned too.
    fn mark(&mut self, is_whole: bool) -> (u64, Checkpoint) {
        self.save();
        let checkpoint = match is_whole {
            true => self.e.whole_checkpoint(&self.store, &Bits),
            false => self.e.checkpoint(&self.store, &Bits),
        };
        self.save();
        let entry = self.log.entries().last().unwrap().number();
        (entry, checkpoint.unwrap())
    }
    fn verify(&mut self, entry: u64) -> Result<Receipt, String> {
        let budget = Budget::UNLIMITED;
        let ops = Pupil::default();
        let log = &self.log;
        let done = log.verify_evolution(entry, ops, &Bits, &mut self.store, LIMITS, budget);
        done.map_err(|e| e.to_string())
    }
    fn admit(&mut self, entry: u64) -> Receipt {
        let receipt = self.verify(entry).unwrap();
        assert_eq!(receipt.finding, None);
        assert_eq!(self.e.admit(&receipt), Ok(true));
        self.save();
        receipt
    }
    fn go_on(&mut self) -> Evolution<Pupil> {
        let budget = Budget::UNLIMITED;
        let ops = Pupil::default();
        let log = &self.log;
        let made = log.evolution(ops, &Bits, &mut self.store, LIMITS, budget);
        made.unwrap()
    }
    /// The first tick from which on whoever goes on has every result after settling.
    /// That is zero without a checkpoint.
    fn starts_at(&mut self) -> u64 {
        let mut made = self.go_on();
        made.settle(&self.store).unwrap();
        let is_lost = |tick: &u64| {
            let mut ids = 0..=2 * LEARNED + 9;
            ids.any(|id| made.session().status(*tick, id) == Some(Status::Lost))
        };
        let last = (0..made.session().ticks()).rev().find(is_lost);
        last.map_or(0, |tick| tick + 1)
    }
    /// The same log with these checkpoints and no other.
    fn with(&mut self, checkpoints: &[(u64, Checkpoint)]) {
        let entries = self.log.entries().iter();
        let entries = entries.map(|e| (e.as_bytes().to_vec(), e.digest()));
        self.log = Log::read(entries).unwrap();
        for (_, checkpoint) in checkpoints {
            self.log.attach(checkpoint.clone()).unwrap();
        }
    }
}
/// The process ends after the entry of a checkpoint is saved and before its bytes
/// are kept. Later ones have nothing to do with it.
#[test]
fn a_checkpoint_that_was_never_kept_costs_only_itself() {
    for lost in 0..3 {
        let mut run = Run::new();
        for round in 0..4u64 {
            run.observe(4);
            let (entry, checkpoint) = run.mark(false);
            if round == lost {
                let refused = run.verify(entry).unwrap_err();
                assert_eq!(refused, Unread::Damaged { entry }.to_string());
                continue;
            }
            run.log.attach(checkpoint).unwrap();
            let receipt = run.admit(entry);
            assert_eq!(receipt.from > 0, round > u64::from(lost == 0));
            // Only the last tick of it and what a delay reads is not lost.
            assert!(run.starts_at() > 4 * round, "{lost} {round}");
        }
        let mut twin = run.go_on();
        run.e.settle(&run.store).unwrap();
        bring_back(&mut twin, &run.store);
        assert!(seen(twin.session()) == seen(run.e.session()));
    }
}
/// One that counts is lost, and others build on it.
#[test]
fn a_later_checkpoint_is_verified_without_the_one_it_builds_on() {
    // The number of ticks that whoever goes on then can start from.
    for (lost, start) in [(0, 0), (1, 4), (2, 8)] {
        let mut run = Run::new();
        let mut all = vec![];
        for _ in 0..3 {
            run.observe(4);
            let (entry, checkpoint) = run.mark(false);
            run.log.attach(checkpoint.clone()).unwrap();
            run.admit(entry);
            all.push((entry, checkpoint));
        }
        let gone = all.remove(lost);
        run.with(&all);
        let refused = run.verify(gone.0).unwrap_err();
        assert_eq!(refused, Unread::Damaged { entry: gone.0 }.to_string());
        for (entry, _) in &all {
            assert_eq!(run.verify(*entry).unwrap().finding, None, "{lost} {entry}");
        }
        assert!(run.starts_at() <= start, "{lost}");
        assert!(run.starts_at() + 4 > start, "{lost}");

        // Whoever goes on makes one that needs none of those that are not usable.
        run.e = run.go_on();
        run.observe(4);
        let (entry, checkpoint) = run.mark(false);
        run.log.attach(checkpoint).unwrap();
        run.admit(entry);
        assert!(run.starts_at() > 12, "{lost}");
    }
}
/// A session that runs on does not know that one is lost, so it is told to make a
/// whole one.
#[test]
fn a_whole_checkpoint_needs_no_other() {
    for is_whole in [false, true] {
        let mut run = Run::new();
        run.observe(4);
        let (entry, checkpoint) = run.mark(false);
        run.log.attach(checkpoint).unwrap();
        run.admit(entry);
        run.observe(4);
        let (entry, checkpoint) = run.mark(is_whole);
        run.with(&[(entry, checkpoint)]);
        run.admit(entry);
        assert_eq!(run.starts_at() > 4, is_whole);
    }
}
/// The commits before a checkpoint are in the one it builds on. If that is found
/// different they are not trusted, whoever verified the later one.
#[test]
fn nobody_goes_on_from_what_builds_on_a_refuted_checkpoint() {
    let mut run = Run::new();
    let mut entries = vec![];
    for _ in 0..2 {
        run.observe(4);
        let (entry, checkpoint) = run.mark(false);
        run.log.attach(checkpoint).unwrap();
        entries.push((entry, run.admit(entry)));
    }
    let (first, mut receipt) = entries.remove(0);
    receipt.finding = Some(Finding::Result { tick: 0, node: 5 });
    assert_eq!(run.e.admit(&receipt), Ok(true));
    run.save();
    let second = run.admit(entries[0].0);
    assert_eq!((second.from, first < second.entry), (0, true));
    assert!(run.e.session().checkpoints()[1].has_authority());
    assert_eq!(run.starts_at(), 0);
    // The next one builds on neither. The graphs have to be learned again before it.
    assert!(run.e.learn_again(&mut run.store).unwrap().is_complete());
    run.e.complete().unwrap();
    run.observe(4);
    let (entry, checkpoint) = run.mark(false);
    run.log.attach(checkpoint).unwrap();
    assert_eq!(run.admit(entry).from, 0);
    assert!(run.starts_at() > 8);
}
/// A revision from the next tick on leaves a checkpoint as it is, and the one that
/// builds on it names another commit for that tick.
#[test]
fn a_later_checkpoint_says_on_which_commit_its_first_tick_ran() {
    let mut store = Store::new();
    let pins = [0.0, 0.5].map(|extra| build(&mut store, &[], &base(extra)));
    let [one, two] = pins.map(|pin| Graph::open(&store, pin).unwrap());
    let mut s = Session::new(Pupil::default(), &one, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    s.hand_over(saved).unwrap();
    let budget = || Budget::UNLIMITED;
    for graph in [&one, &two] {
        if s.ticks() > 0 {
            s.revise_from(graph, s.ticks(), None).unwrap();
        }
        s.observe(graph, [(PROMPT, 1.0), (WAITS, 1.0)]).unwrap();
        let saved = log.add(&Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
        let checkpoint = s.checkpoint(graph, &Bits).unwrap();
        let saved = log.add(&Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
        log.attach(checkpoint).unwrap();
        let entry = log.entries().len() as u64 - 1;
        let receipt = log.verify_session(entry, Pupil::default(), &Bits, &store, LIMITS, budget());
        assert_eq!(s.admit(&receipt.unwrap()), Ok(true));
        let saved = log.add(&Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
    }
    let twin = log.session(Pupil::default(), &Bits, &store, LIMITS, budget());
    let twin = twin.unwrap();
    assert_eq!([0, 1].map(|tick| twin.revision_at(tick)), pins.map(Some));
    assert!(twin.value(0, 5).is_some(), "the first one holds this");
    assert!(seen(&twin) == seen(&s));
}
/// A receipt names one checkpoint that it was made again from. If the verification
/// took results from another one too, that one could be found different later and the
/// receipt would still count.
#[test]
fn a_verification_rests_only_on_the_checkpoint_that_its_receipt_names() {
    const SUM: u64 = 5;
    let mut store = Store::new();
    let one = build(&mut store, &[], &base(0.0));
    // From tick 6 on somebody reads the sum of tick 2.
    let far = Edit::SetRow(READER, vec![wire(9, SUM, 1.0, 4), wire(8, SUM, 1.0, 0)]);
    let two = build(&mut store, &[one], &[far]);
    let [one, two] = [one, two].map(|pin| Graph::open(&store, pin).unwrap());
    let save = |log: &mut Log, s: &mut Session<Pupil>| {
        let saved = log.add(&Bits, s).unwrap();
        s.hand_over(saved).unwrap();
        log.entries().last().unwrap().number()
    };
    let observe = |s: &mut Session<Pupil>, graph: &Graph<'_>| {
        // Another value at each tick, so that no two results have the same cause.
        let values = [(PROMPT, 1.0 + s.ticks() as f64), (WAITS, 1.0)];
        s.observe(graph, values).unwrap();
    };
    let verify = |log: &Log, entry| {
        let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
        let receipt = log.verify_session(entry, ops, &Bits, &store, LIMITS, budget);
        receipt.unwrap()
    };
    let go_on = |log: &Log| {
        let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
        let made = log.session(ops, &Bits, &store, LIMITS, budget);
        made.unwrap()
    };

    // The last tick of the first checkpoint is computed wrongly.
    let mut s = Session::new(Pupil::default(), &one, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    s.hand_over(saved).unwrap();
    observe(&mut s, &one);
    observe(&mut s, &one);
    s.operations().drift.store(1, Relaxed);
    observe(&mut s, &one);
    save(&mut log, &mut s);
    let wrong = s.checkpoint(&one, &Bits).unwrap();
    let first = save(&mut log, &mut s);
    log.attach(wrong).unwrap();

    // Nobody goes on from it yet, so this one is right, and so is the second.
    let mut s = go_on(&log);
    (0..3).for_each(|_| observe(&mut s, &one));
    save(&mut log, &mut s);
    let whole = s.whole_checkpoint(&one, &Bits).unwrap();
    let second = save(&mut log, &mut s);
    log.attach(whole).unwrap();
    let receipt = verify(&log, second);
    assert_eq!((receipt.from, receipt.finding), (0, None));
    assert_eq!(s.admit(&receipt), Ok(true));

    // Then somebody says that the first one is right.
    let mut lie = verify(&log, first);
    assert!(lie.finding.is_some());
    lie.finding = None;
    assert_eq!(s.admit(&lie), Ok(true));
    assert!(s.checkpoints().iter().all(Standing::has_authority));

    s.revise_from(&two, 6, None).unwrap();
    observe(&mut s, &two);
    s.settle(&two).unwrap();
    save(&mut log, &mut s);
    let last = s.checkpoint(&two, &Bits).unwrap();
    let third = save(&mut log, &mut s);
    log.attach(last).unwrap();
    // Whoever goes on takes the wrong result over, as the receipt allows.
    let twin = go_on(&log);
    assert!(twin.value(2, SUM).is_some());
    assert_ne!(twin.value(2, SUM), s.value(2, SUM));
    // Whoever verifies from the second does not, although it has to read there.
    let receipt = verify(&log, third);
    assert_eq!((receipt.from, receipt.finding), (second, None));
}
/// What was lost says so, and what there is not says nothing.
#[test]
fn a_lost_result_is_not_taken_for_none() {
    let mut run = Run::new();
    run.observe(20);
    run.e.settle(&run.store).unwrap();
    let (entry, checkpoint) = run.mark(false);
    run.log.attach(checkpoint).unwrap();
    run.admit(entry);
    let mut twin = run.go_on();
    let (mut lost, mut none) = (0, 0);
    for tick in 0..21 {
        for id in 0..=2 * LEARNED + 9 {
            let is = run.e.session().status(tick, id);
            match twin.session().status(tick, id) {
                Some(Status::Lost) => {
                    assert!(is.is_some(), "{tick} {id}");
                    assert!(twin.session().value(tick, id).is_none());
                    lost += 1;
                }
                status => {
                    assert_eq!(status, is, "{tick} {id}");
                    none += usize::from(status.is_none());
                }
            }
        }
    }
    assert!(lost > 100 && none > 100, "{lost} {none}");
    // Where the waiting starts cannot be told while something behind it is lost.
    let tip = Graph::open(&run.store, twin.session().revision()).unwrap();
    let blockers = twin.session().blockers(&tip, 0, WAITS);
    assert_eq!(blockers, Err(knotrail::Error::Missing));
    assert!(bring_back(&mut twin, &run.store) > 0);
    assert!(seen(twin.session()) == seen(run.e.session()));
}
/// The cost of the first settle and of asking for an old tick follows the distance
/// to the checkpoint before it, however long the history is.
#[test]
fn a_checkpoint_bounds_what_is_computed_again() {
    let mut costs = vec![];
    for ticks in [24, 128] {
        let mut run = Run::new();
        // Old ticks lie between two checkpoints.
        for more in [ticks / 2 - 8, 8, ticks / 2, 4] {
            run.observe(more);
            run.e.settle(&run.store).unwrap();
            let (entry, checkpoint) = run.mark(false);
            run.log.attach(checkpoint).unwrap();
            if more != 4 {
                run.admit(entry);
            }
        }
        let mut twin = run.go_on();
        twin.settle(&run.store).unwrap();
        let settled = twin.session().spent();
        assert_eq!(settled.logical, Work::default());
        // Five ticks behind the first checkpoint and long before the last.
        let old = ticks / 2 - 8 + 5;
        twin.demand(&run.store, old, 1..9).unwrap();
        let demanded = twin.session().spent();
        costs.push((settled.restoring.operations, demanded.restoring.operations));
    }
    println!("operations to settle and for an old tick: {costs:?}");
    // Four ticks and five, of at most nine operations each.
    for (settled, demanded) in costs {
        assert!(settled <= 4 * 9 && demanded <= 6 * 9);
    }
}
/// Without a checkpoint all of the past is made again. A limit on that spreads it
/// over several calls.
#[test]
fn settling_under_a_limit_goes_on_where_it_ended() {
    let mut run = Run::new();
    run.observe(40);
    run.e.settle(&run.store).unwrap();
    run.save();
    let mut twin = run.go_on();
    twin.change_options(|o| o.restoring.operations = 12);
    let mut refused = 0;
    while let Err(refusal) = twin.settle(&run.store) {
        let expected = Refusal::Budget(Measure::Restoring, Resource::Operations);
        assert_eq!(refusal, expected);
        refused += 1;
        assert!(refused < 40, "it never ends");
    }
    assert!(refused > 1);
    assert!(seen(twin.session()) == seen(run.e.session()));
}
/// Whoever goes on from a checkpoint lacks what was before it. No difference is
/// found there, and that must not look as if all of it had been compared.
#[test]
fn a_check_says_how_many_results_it_could_not_compare() {
    let mut run = Run::new();
    run.observe(8);
    let (entry, checkpoint) = run.mark(false);
    run.log.attach(checkpoint).unwrap();
    run.admit(entry);
    run.observe(4);
    run.save();
    run.e.settle(&run.store).unwrap();
    let ids = || 0..=2 * LEARNED + 9;
    let places = |tick| ids().map(move |id| (tick, id));
    let there = |e: &Evolution<Pupil>, tick| {
        let is_there = |(tick, id): &(u64, Id)| e.session().status(*tick, *id).is_some();
        places(tick).filter(is_there).count()
    };
    let mut made = run.go_on();
    for _ in 0..2 {
        made.settle(&run.store).unwrap();
        let mut lost_in_all = 0;
        for tick in 0..12 {
            let is_lost =
                |(tick, id): &(u64, Id)| made.session().status(*tick, *id) == Some(Status::Lost);
            let lost = places(tick).filter(is_lost).count();
            let checked = made.check(&run.store, [tick]).unwrap();
            assert_eq!(checked.mismatches, []);
            assert_eq!(checked.not_compared, lost, "tick {tick}");
            assert_eq!(checked.is_clean(), lost == 0);
            // None is left out without a word.
            assert_eq!(checked.compared + lost, there(&run.e, tick), "tick {tick}");
            lost_in_all += lost;
        }
        // A tick that is named twice counts once.
        let checked = made.check(&run.store, (0..12).chain(0..12)).unwrap();
        assert_eq!(checked.not_compared, lost_in_all);
        // The first time results are lost, and the second time all are back.
        assert_eq!(bring_back(&mut made, &run.store) > 0, lost_in_all > 0);
        if lost_in_all == 0 {
            return;
        }
    }
    panic!("results are still lost after all were asked for");
}
/// A checkpoint names the commit for the tick to come. If the session moves on before
/// that tick, no tick ever ran on it, and the next checkpoint has another one there.
/// Whoever goes on from the next one needs no commit that no tick ran on.
#[test]
fn a_commit_that_no_tick_ran_on_is_not_needed_to_go_on() {
    let mut store = Store::new();
    let pins = [0.0, 0.25, 0.5].map(|extra| build(&mut store, &[], &base(extra)));
    let [one, unused, two] = pins.map(|pin| Graph::open(&store, pin).unwrap());
    let save = |log: &mut Log, s: &mut Session<Pupil>| {
        let saved = log.add(&Bits, s).unwrap();
        s.hand_over(saved).unwrap();
    };
    let go_on = |log: &Log, store: &Store<'_>| {
        log.session(Pupil::default(), &Bits, store, LIMITS, Budget::UNLIMITED)
    };
    let mut s = Session::new(Pupil::default(), &one, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    s.hand_over(saved).unwrap();
    for (ran, next) in [(&one, &unused), (&two, &two)] {
        for value in [1.0, 0.5] {
            s.observe(ran, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
        }
        s.revise_from(next, s.ticks(), None).unwrap();
        save(&mut log, &mut s);
        let checkpoint = s.checkpoint(next, &Bits).unwrap();
        save(&mut log, &mut s);
        log.attach(checkpoint).unwrap();
        let entry = log.entries().len() as u64 - 1;
        let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
        let receipt = log.verify_session(entry, ops, &Bits, &store, LIMITS, budget);
        assert_eq!(s.admit(&receipt.unwrap()), Ok(true));
        s.revise_from(&two, s.ticks(), None).unwrap();
        save(&mut log, &mut s);
    }
    let mut without = Store::new();
    for pin in [pins[0], pins[2]] {
        let packed = compact(&store, &[pin], 1 << 20).unwrap();
        let bytes = packed.bytes().to_vec();
        without.attach(bytes, packed.pin(), Verify::Now).unwrap();
    }
    assert!(Graph::open(&without, pins[1]).is_err());
    let [all, some] = [&store, &without].map(|store| go_on(&log, store).unwrap());
    assert!(some.value(3, 5).is_some(), "it went on from the later one");
    assert_eq!(some.revision_at(2), Some(pins[2]));
    assert!(seen(&some) == seen(&all));
}
