//! A corrected history must equal one in which every step ran in order.
use knotrail::replay::{Bounds, Refused, Replay, Steps, View};
use std::{
    cell::Cell,
    collections::BTreeSet,
    panic::{catch_unwind, AssertUnwindSafe},
};

const KEYS: u64 = 12;
const TOPICS: u64 = 3;

/// What one step does, with keys by number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Set(u64, u64),
    /// Add one value to another.
    Add(u64, u64),
    /// Copy a value if a third one is odd. Otherwise the source is not read.
    CopyIf(u64, u64, u64),
    Remove(u64),
    /// Write how many keys a topic has.
    Count(u64, u64),
    /// Write only if a key has no value.
    Claim(u64, u64),
    /// Write, read that again, and count its topic.
    Own(u64, u64),
    /// Make something named after the step.
    New(u64),
    /// Refuse if a key has a value above a bound.
    Guard(u64, u64),
    /// Panic if a key has a value above a bound.
    Panic(u64, u64),
}
#[derive(Debug, PartialEq)]
enum Failure {
    Guard,
    Refused(Refused),
}
impl From<Refused> for Failure {
    fn from(refused: Refused) -> Self {
        Self::Refused(refused)
    }
}
#[derive(Default)]
struct Machine {
    ran: Cell<u64>,
}
/// Numbers of new things begin here. They are in a topic of their own.
const NEW: u64 = 1000;
impl Steps for Machine {
    type Step = Do;
    type Key = u64;
    type Topic = u64;
    type Value = u64;
    type Error = Failure;
    fn topic(key: &u64) -> u64 {
        if *key >= NEW {
            TOPICS
        } else {
            key % TOPICS
        }
    }
    fn run(&self, step: &Do, state: &mut View<'_, Self>) -> Result<(), Failure> {
        self.ran.set(self.ran.get() + 1);
        match *step {
            Do::Set(key, value) => state.set(key, value),
            Do::Add(from, to) => {
                let sum = state.get(&from)?.unwrap_or(1) + state.get(&to)?.unwrap_or(0);
                state.set(to, sum % 100);
            }
            Do::CopyIf(from, to, condition) => {
                if state.get(&condition)?.is_some_and(|n| n % 2 == 1) {
                    match state.get(&from)? {
                        Some(value) => state.set(to, value),
                        None => state.remove(to),
                    }
                }
            }
            Do::Remove(key) => state.remove(key),
            Do::Count(topic, to) => {
                let found = state.under(&topic)?.len() as u64;
                state.set(to, found);
            }
            Do::Claim(key, value) => {
                if state.get(&key)?.is_none() {
                    state.set(key, value);
                }
            }
            Do::Own(key, value) => {
                state.set(key, value);
                assert_eq!(state.get(&key)?, Some(value));
                let topic = Self::topic(&key);
                assert!(state.under(&topic)?.contains(&key));
                state.remove(key);
                assert!(!state.under(&topic)?.contains(&key));
                state.set(key, value + 1);
            }
            Do::New(from) => {
                let value = state.get(&from)?.unwrap_or(7);
                state.set(NEW + state.position(), value);
            }
            Do::Guard(key, most) => {
                // What a refused step wrote must be gone.
                state.set(key, 99);
                if state.under(&0)?.len() as u64 > most {
                    return Err(Failure::Guard);
                }
                state.remove(key);
            }
            Do::Panic(key, most) => {
                assert!(state.get(&key)?.unwrap_or(0) <= most, "a step panicked");
            }
        }
        Ok(())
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
    fn step(&mut self) -> Do {
        let (a, b) = (self.next(KEYS), self.next(KEYS));
        match self.next(24) {
            0..=3 => Do::Set(a, self.next(9)),
            4..=8 => Do::Add(a, b),
            9..=12 => Do::CopyIf(a, b, self.next(KEYS)),
            13..=15 => Do::Remove(a),
            16..=17 => Do::Count(self.next(TOPICS + 1), b),
            18 => Do::Claim(a, self.next(9)),
            19 => Do::Own(a, self.next(9)),
            20..=21 => Do::New(a),
            22 => Do::Guard(a, 2 + self.next(3)),
            _ => Do::Panic(a, self.next(9)),
        }
    }
}
type Seen = (Option<BTreeSet<u64>>, Option<BTreeSet<u64>>);
/// States before each step, what each one read, and the keys of each topic.
type All = (Vec<Vec<Option<u64>>>, Vec<Seen>, Vec<Vec<u64>>);
fn all(replay: &Replay<Machine>) -> All {
    let keys = || (0..KEYS).chain(NEW..NEW + replay.len());
    let states = (0..=replay.len()).map(|at| {
        keys()
            .map(|key| replay.get_before(at, &key).copied())
            .collect()
    });
    let read = |at| {
        (
            replay.keys_read(at).cloned(),
            replay.topics_read(at).cloned(),
        )
    };
    let topics = (0..=TOPICS).map(|topic| replay.under(&topic).copied().collect());
    (
        states.collect(),
        (0..replay.len()).map(read).collect(),
        topics.collect(),
    )
}
const FREE: Bounds<'static> = Bounds {
    runs: u64::MAX,
    reads: u64::MAX,
    stop: None,
};
type Corrections = Vec<(u64, Option<Do>)>;
/// Run everything in order. None if a step refuses or panics.
fn cold(steps: &[Option<Do>]) -> Option<Replay<Machine>> {
    catch_unwind(|| {
        let mut replay = Replay::new(Machine::default());
        for step in steps {
            // A withdrawn step keeps its place.
            let at = replay.push(step.unwrap_or(Do::Own(0, 0)), &FREE).ok()?;
            if step.is_none() {
                replay.amend([(at, None)], &FREE).ok()?;
            }
        }
        Some(replay)
    })
    .ok()
    .flatten()
}
fn random_corrections(random: &mut Random, len: u64) -> Corrections {
    let count = 1 + random.next(3);
    let one = |_| {
        (
            random.next(len),
            (random.next(5) > 0).then(|| random.step()),
        )
    };
    (0..count).map(one).collect()
}
#[test]
fn a_correction_equals_running_every_step_again() {
    random_corrections_equal_cold_runs(1..=150);
}
#[test]
#[ignore = "slow"]
fn many_more_corrections_equal_running_every_step_again() {
    random_corrections_equal_cold_runs(1_000..=4_000);
}
fn random_corrections_equal_cold_runs(seeds: std::ops::RangeInclusive<u64>) {
    std::panic::set_hook(Box::new(|_| ()));
    let (mut made, mut refused, mut panicked, mut spared, mut ran) = (0, 0, 0, 0, 0);
    for seed in seeds {
        let random = &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut steps: Vec<Option<Do>> = vec![];
        let mut warm = Replay::new(Machine::default());
        for _ in 0..60 {
            if steps.len() < 5 || random.next(3) > 0 {
                let (step, before) = (random.step(), all(&warm));
                match catch_unwind(AssertUnwindSafe(|| warm.push(step, &FREE))) {
                    Ok(Ok(at)) => {
                        assert_eq!(at, steps.len() as u64);
                        steps.push(Some(step));
                    }
                    _ => assert_eq!(all(&warm), before),
                }
                continue;
            }
            let corrections = random_corrections(random, steps.len() as u64);
            let mut wanted = steps.clone();
            for (at, step) in &corrections {
                wanted[*at as usize] = *step;
            }
            let (before, expected) = (all(&warm), cold(&wanted));
            // Trying it changes nothing and shows the same.
            let trial = catch_unwind(AssertUnwindSafe(|| {
                warm.trial(corrections.clone(), &FREE, |tried, report| {
                    (all(tried), report.clone())
                })
            }));
            assert_eq!(all(&warm), before);
            let old: Vec<_> = (0..KEYS).map(|key| warm.get(&key).copied()).collect();
            warm.operations().ran.set(0);
            let done = catch_unwind(AssertUnwindSafe(|| warm.amend(corrections, &FREE)));
            match (done, expected) {
                (Ok(Ok(report)), Some(cold)) => {
                    assert_eq!(all(&warm), all(&cold));
                    assert_eq!(trial.unwrap().unwrap(), (all(&warm), report.clone()));
                    assert_eq!(report.ran.len() as u64, warm.operations().ran.get());
                    assert!(report.ran.is_sorted_by(|a, b| a < b));
                    for key in 0..KEYS {
                        let change = report.changed.iter().find(|c| c.key == key);
                        let new = warm.get(&key).copied();
                        assert_eq!(change.is_some(), old[key as usize] != new);
                        if let Some(change) = change {
                            assert_eq!((change.before, change.after), (old[key as usize], new));
                        }
                    }
                    ran += report.ran.len();
                    spared += wanted.iter().flatten().count() - report.ran.len();
                    steps = wanted;
                    made += 1;
                }
                (Ok(Err(failure)), None) => {
                    assert_eq!(failure, Failure::Guard);
                    assert_eq!(all(&warm), before);
                    refused += 1;
                }
                (Err(_), None) => {
                    assert_eq!(all(&warm), before);
                    panicked += 1;
                }
                (done, cold) => panic!("{} {}", done.is_ok(), cold.is_some()),
            }
        }
    }
    let _ = std::panic::take_hook();
    assert!(
        made > 1_000 && refused > 25 && panicked > 25 && spared > ran,
        "{made} {refused} {panicked} {spared} {ran}"
    );
}
fn chain(steps: u64) -> Replay<Machine> {
    let mut replay = Replay::new(Machine::default());
    for at in 0..steps {
        let step = if at == 0 {
            Do::Set(0, 1)
        } else {
            Do::Add(at - 1, at)
        };
        replay.push(step, &FREE).unwrap();
    }
    replay
}
#[test]
fn a_correction_is_refused_at_every_bound_and_leaves_no_trace() {
    let mut replay = chain(9);
    let before = all(&replay);
    let correction = [(0, Some(Do::Set(0, 2)))];
    let free = replay.trial(correction, &FREE, |_, report| report.clone());
    let free = free.unwrap();
    assert_eq!((free.ran.len(), free.reads), (9, 16));
    let refused = |refused| Err(Failure::Refused(refused));
    for runs in 0..9 {
        let bounds = Bounds { runs, ..FREE };
        assert_eq!(replay.amend(correction, &bounds), refused(Refused::Runs));
        assert_eq!(all(&replay), before);
    }
    for reads in 0..16 {
        let bounds = Bounds { reads, ..FREE };
        assert_eq!(replay.amend(correction, &bounds), refused(Refused::Reads));
        assert_eq!(all(&replay), before);
    }
    let asked = Cell::new(0);
    // Once before each step and each read, and for each step reached.
    for stop_at in 0..9 + 16 + 8 {
        asked.set(0);
        let stop = || asked.replace(asked.get() + 1) >= stop_at;
        let bounds = Bounds {
            stop: Some(&stop),
            ..FREE
        };
        assert_eq!(replay.amend(correction, &bounds), refused(Refused::Stopped));
        assert_eq!(all(&replay), before);
    }
    let exact = Bounds {
        runs: 9,
        reads: 16,
        stop: None,
    };
    assert_eq!(replay.amend(correction, &exact), Ok(free));
    let unknown = replay.amend([(9, None)], &FREE);
    assert_eq!(unknown, refused(Refused::Unknown(9)));
}
#[test]
fn a_step_that_ignores_a_refusal_is_refused_all_the_same() {
    struct Deaf;
    impl Steps for Deaf {
        type Step = ();
        type Key = u64;
        type Topic = ();
        type Value = u64;
        type Error = Refused;
        fn topic(_: &u64) {}
        fn run(&self, (): &(), state: &mut View<'_, Self>) -> Result<(), Refused> {
            let seen = (0..3).filter(|key| state.get(key).is_ok()).count();
            state.set(0, seen as u64);
            Ok(())
        }
    }
    let mut replay = Replay::new(Deaf);
    let bounds = Bounds {
        reads: 2,
        ..Bounds::default()
    };
    assert_eq!(replay.push((), &bounds), Err(Refused::Reads));
    assert!(replay.is_empty() && replay.get(&0).is_none());
}
#[test]
fn settled_steps_keep_their_state_and_later_ones_can_still_be_corrected() {
    for seed in 1..=300u64 {
        let random = &mut Random(seed.wrapping_mul(0xD134_2543_DE82_EF95));
        let mut steps = vec![];
        let mut warm = Replay::new(Machine::default());
        while steps.len() < 30 {
            let step = random.step();
            if !matches!(step, Do::Guard(..) | Do::Panic(..)) {
                warm.push(step, &FREE).unwrap();
                steps.push(Some(step));
            }
        }
        let mut settled = random.next(31);
        warm.settle(settled);
        for _ in 0..12 {
            if random.next(4) == 0 {
                settled = settled.max(random.next(31));
                warm.settle(settled);
            }
            let at = random.next(30);
            let step = random.step();
            if matches!(step, Do::Guard(..) | Do::Panic(..)) {
                continue;
            }
            let outcome = warm.amend([(at, Some(step))], &FREE);
            if at < settled {
                assert_eq!(outcome, Err(Failure::Refused(Refused::Unknown(at))));
                assert!(warm.step(at).is_none() && warm.keys_read(at).is_none());
                continue;
            }
            outcome.unwrap();
            steps[at as usize] = Some(step);
        }
        let cold = cold(&steps).unwrap();
        let (warm, cold) = (all(&warm), all(&cold));
        assert_eq!(warm.0[settled as usize..], cold.0[settled as usize..]);
        assert_eq!(warm.1[settled as usize..], cold.1[settled as usize..]);
        assert_eq!(warm.2, cold.2);
    }
}
#[test]
fn a_removal_that_is_settled_later_does_not_bring_the_old_value_back() {
    let mut replay = Replay::new(Machine::default());
    replay.push(Do::Set(1, 5), &FREE).unwrap();
    replay.settle(1);
    replay.push(Do::Remove(1), &FREE).unwrap();
    replay.settle(2);
    assert_eq!(replay.get(&1), None);
    assert_eq!(replay.under(&1).count(), 0);
}
#[test]
fn withdrawing_can_be_stopped_too() {
    let mut replay = chain(9);
    let before = all(&replay);
    let bounds = Bounds {
        stop: Some(&|| true),
        ..FREE
    };
    let withdrawn = replay.amend((0..9).map(|at| (at, None)), &bounds);
    assert_eq!(withdrawn, Err(Failure::Refused(Refused::Stopped)));
    assert_eq!(all(&replay), before);
}
#[test]
fn a_correction_that_reaches_too_many_steps_is_refused_before_it_collects_them() {
    const READERS: u64 = 1000;
    let mut replay = Replay::new(Machine::default());
    replay.push(Do::Set(0, 1), &FREE).unwrap();
    for at in 1..=READERS {
        replay.push(Do::Add(0, at), &FREE).unwrap();
    }
    let asked = Cell::new(0);
    let count = || {
        asked.set(asked.get() + 1);
        false
    };
    let bounds = Bounds {
        runs: 3,
        stop: Some(&count),
        ..FREE
    };
    let refused = replay.amend([(0, Some(Do::Set(0, 2)))], &bounds);
    assert_eq!(refused, Err(Failure::Refused(Refused::Runs)));
    // Before the first step, and for as many as it takes to be sure.
    assert_eq!(asked.get(), 1 + 3);
}
/// Panics at a chosen call of the consumer's own code.
mod fuse {
    use super::*;

    thread_local!(static LEFT: Cell<u64> = const { Cell::new(u64::MAX) });
    pub fn light(calls: u64) {
        LEFT.set(calls);
    }
    fn burn() {
        let left = LEFT.get();
        LEFT.set(left.wrapping_sub(1));
        assert!(left != 0, "the fuse");
    }
    #[derive(Debug)]
    pub struct Held(pub u64);
    impl Clone for Held {
        fn clone(&self) -> Self {
            burn();
            Self(self.0)
        }
    }
    impl PartialEq for Held {
        fn eq(&self, other: &Self) -> bool {
            burn();
            self.0 == other.0
        }
    }
    /// A key that has no topic.
    pub const UNLUCKY: u64 = 13;
    /// Adds one value to another, and refuses above a bound.
    pub struct Sums;
    impl Steps for Sums {
        type Step = (u64, u64, u64);
        type Key = u64;
        type Topic = u64;
        type Value = Held;
        type Error = Refused;
        fn topic(key: &u64) -> u64 {
            assert_ne!(*key, UNLUCKY, "no topic");
            key % 2
        }
        fn run(&self, step: &Self::Step, state: &mut View<'_, Self>) -> Result<(), Refused> {
            burn();
            let (from, to, more) = *step;
            let held = state.get(&from)?.map_or(0, |held| held.0);
            let near = state.under(&(to % 2))?.len() as u64;
            if held + more > 90 {
                return Err(Refused::Unknown(77));
            }
            state.set(to, Held(held + more + near));
            Ok(())
        }
    }
    pub type State = Vec<(Option<(u64, u64, u64)>, Vec<Option<u64>>)>;
    pub fn state(replay: &Replay<Sums>) -> State {
        let held = |at, key| replay.get_before(at, &key).map(|held| held.0);
        let one = |at| {
            let values = (0..9).map(|key| held(at, key)).collect();
            (replay.step(at).copied(), values)
        };
        (0..=replay.len()).map(one).collect()
    }
}
#[test]
fn a_panic_in_a_value_or_a_topic_leaves_no_trace_either() {
    use fuse::{light, state, Sums, UNLUCKY};
    let made = || {
        let mut replay = Replay::new(Sums);
        for at in 0..8 {
            let step = (at % 3, (at + 1) % 4, at);
            replay.push(step, &Bounds::default()).unwrap();
        }
        replay
    };
    std::panic::set_hook(Box::new(|_| ()));
    let before = state(&made());
    let mut panicked = 0;
    // A push, a correction, one that a step refuses, and a trial.
    for call in 0..4 {
        for calls in 0.. {
            let mut replay = made();
            let free = Bounds::default();
            light(calls);
            let outcome = catch_unwind(AssertUnwindSafe(|| match call {
                0 => _ = replay.push((0, 8, 1), &free),
                1 => _ = replay.amend([(0, Some((0, 1, 5)))], &free).unwrap(),
                2 => _ = replay.amend([(0, Some((0, 1, 85)))], &free).unwrap_err(),
                _ => replay
                    .trial([(0, Some((0, 7, 5)))], &free, |_, _| ())
                    .unwrap(),
            }));
            light(u64::MAX);
            if outcome.is_ok() {
                break;
            }
            assert_eq!(state(&replay), before, "call {call} after {calls}");
            panicked += 1;
        }
    }
    let mut replay = made();
    let unlucky = [(0, Some((0, 1, 5))), (3, Some((0, UNLUCKY, 5)))];
    let correction = || replay.amend(unlucky, &Bounds::default());
    assert!(catch_unwind(AssertUnwindSafe(correction)).is_err());
    assert_eq!(state(&replay), before);
    let _ = std::panic::take_hook();
    assert!(panicked > 40, "{panicked}");
}
