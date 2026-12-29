#![cfg(all(feature = "compute", feature = "sqlite"))]
//! One evolution goes on without a stop. Its twin is saved and opened again after
//! every call, in a store that is read anew. Nobody can tell them apart.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;
#[path = "saved/scratch.rs"]
mod scratch;

use history::mix;
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, LEARNED, LIMITS};
use logged::{seen, Bits, Pupil, Seen, PROMPT, WAITS};
use random::Random;
use rusqlite::Connection;
use scratch::Scratch;
use std::sync::Arc;

const NAME: &str = "twin";
const ROOMY: u64 = 1 << 24;

/// What the histories came across.
#[derive(Debug, Default)]
struct Met {
    refused: usize,
    over_budget: usize,
    learned: usize,
    pending: usize,
    /// Opened with everything settled, and with something in doubt.
    whole: usize,
    partly: usize,
    /// Saves of something in doubt by a twin that holds few ticks, and those of them after
    /// which something else had no row either.
    in_doubt: usize,
    beside_a_gap: usize,
}
/// How the twin is kept.
#[derive(Clone, Copy)]
struct Way {
    room: u64,
    is_indexed: bool,
    /// Whether it holds the results of few ticks, another number after each opening.
    is_limited: bool,
}
#[derive(Clone, Copy)]
struct Told {
    choice: u64,
    tick: u64,
    node: u64,
    value: f64,
    waits: Option<f64>,
    other: bool,
    base: Pin,
    /// Logical operations allowed.
    most: u64,
}
impl Told {
    fn any(r: &mut Random, ticks: u64, bases: &[Pin]) -> Self {
        Self {
            choice: r.next(19),
            tick: r.next(ticks + 1),
            node: match r.next(4) {
                0 => LEARNED + r.next(9),
                _ => 1 + r.next(8),
            },
            value: r.number(),
            waits: (r.next(3) > 0).then(|| r.number()),
            other: r.next(9) == 0,
            base: bases[r.next(bases.len() as u64) as usize],
            most: if r.next(5) == 0 { r.next(40) } else { u64::MAX },
        }
    }
    /// Do it. Says how it ended, with the commits that it learned.
    fn to(&self, e: &mut Evolution<Pupil>, store: &mut Store<'_>) -> (String, Spent) {
        let Self {
            tick, node, value, ..
        } = *self;
        e.change_options(|o| o.budget.logical.operations = self.most);
        let mut observed = vec![(PROMPT, value)];
        observed.extend(self.waits.map(|value| (WAITS, value)));
        observed.extend(self.other.then_some((node, value + 1.0)));
        let judged = PROMPT + node % 2;
        let done = match self.choice {
            0..=7 => e.observe(store, observed),
            8..=10 => e.intervene(store, tick, node, Some(value)),
            11 | 12 => e.intervene(store, tick, node, None),
            13 | 14 => e.withdraw(store, tick, judged),
            15 => e.reinstate(store, tick, judged),
            16 => e.rebase(store, self.base),
            17 => e.probe(|probe| {
                _ = probe.intervene(store, tick, node, Some(value));
                probe.observe(store, observed)
            }),
            _ => {
                // This is no call that spends anything.
                e.release(store, tick).unwrap();
                e.change_options(|o| o.budget = Budget::UNLIMITED);
                return (String::new(), Spent::default());
            }
        };
        let spent = e.session().spent();
        e.change_options(|o| o.budget = Budget::UNLIMITED);
        let done = done.map(|evolved| evolved.commits.iter().map(Commit::pin).collect::<Vec<_>>());
        (format!("{done:?}"), spent)
    }
}
fn history_of(seed: u64, way: Way, calls: usize, met: &mut Met) {
    let Way {
        room,
        is_indexed,
        is_limited,
    } = way;
    let mut limits = LIMITS;
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let bases = [0.0, 0.25, 1.5].map(|extra| {
        let first = commit(&store, &[], &base(extra)).unwrap();
        repo.publish(&format!("base {extra}"), &first, &[]).unwrap();
        first.admit(&mut store).unwrap()
    });
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let values = mix(seed);
    // Of the graphs before the first tick. The one that never stops has none.
    let indexes = bases.map(|base| {
        let graph = Graph::open(&store, base).unwrap();
        DeclaredIndex::build(&Pupil::new(values), &graph).unwrap()
    });
    let first = Graph::open(&store, bases[0]).unwrap();
    let mut one = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
    let mut twin = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
    let mut other = repo.load(Verify::OnRead).unwrap();
    for call in 0..calls {
        let at = || format!("seed {seed} room {room} call {call}");
        if is_limited {
            limits.held_ticks = r.next(4);
            twin.change_options(|o| o.held_ticks = limits.held_ticks);
            let evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize];
            for e in [&mut one, &mut twin] {
                e.change_options(|o| o.evaluation = evaluation);
            }
        }
        let told = Told::any(&mut r, one.session().ticks(), &bases);
        let mut told = told;
        let (mut done, mut spent) = told.to(&mut one, &mut store);
        let (mut again, mut spent_again) = told.to(&mut twin, &mut other);
        if is_limited && done.contains("Budget") {
            // With a limit the same work comes in another order, so how much of it fitted in
            // can differ. All of it is the same, and then it is not refused for that.
            assert_eq!(done, again, "{}", at());
            let most = spent.logical.operations.max(spent_again.logical.operations);
            assert!(most <= told.most, "{}", at());
            met.over_budget += 1;
            told.most = u64::MAX;
            (done, spent) = told.to(&mut one, &mut store);
            (again, spent_again) = told.to(&mut twin, &mut other);
            assert!(!done.contains("Budget"), "{}", at());
        }
        assert_eq!(done, again, "{}", at());
        // One that is refused can have come further before it met what it lacked.
        if room == ROOMY || is_limited || !done.contains("Budget") {
            assert_eq!(spent.logical, spent_again.logical, "{}", at());
        }
        met.refused += usize::from(done.starts_with("Err"));
        met.over_budget += usize::from(done.contains("Budget"));
        // Now and then what is in doubt stays so while it is saved.
        let is_settled = r.next(4) > 0;
        if is_settled {
            one.settle(&store).unwrap();
            twin.settle(&other).unwrap();
            let right = seen(one.session());
            match is_limited {
                true => seen(twin.session()).assert_part_of(&right, &at),
                false => assert!(right == seen(twin.session()), "{}", at()),
            }
        }
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, room).unwrap());
        sessions.save_evolution(&mut repo, NAME, &mut twin).unwrap();
        if is_indexed {
            let session = twin.session();
            let first = session.revision_at(0).unwrap_or(session.revision());
            let which = bases.iter().position(|base| *base == first).unwrap();
            sessions
                .save_index(&mut repo, NAME, &indexes[which])
                .unwrap();
        }
        if r.next(12) == 0 {
            let whole = repo.load(Verify::OnRead).unwrap();
            repo.compact(&whole, &[], 1 << 20).unwrap();
        }
        assert!(sessions.held(&repo).unwrap() <= room, "{}", at());
        let mut db = Connection::open(&file).unwrap();
        let audit = tables::audit(&db.transaction().unwrap(), &repo.lineage(), NAME);
        let is_known = audit.as_ref().is_ok_and(|serving| !serving.charges_unknown);
        assert!(is_known, "{} {audit:?}", at());
        let gaps = "SELECT max(gaps) FROM knotrail_derived";
        let gaps: i64 = db.query_row(gaps, [], |row| row.get(0)).unwrap();

        other = repo.load(Verify::OnRead).unwrap();
        let ops = Pupil::new(values);
        let opened = sessions.open_evolution(&repo, NAME, ops, &mut other, limits.clone());
        let before = seen(twin.session());
        twin = opened.unwrap().unwrap();
        assert_eq!(sessions.rejected(), 0);
        assert_eq!(twin.session().is_indexed(), is_indexed, "{}", at());
        // From here on it is charged like the one that never stopped.
        assert!(!twin.session().owes(), "{}", at());
        if is_limited {
            met.in_doubt += usize::from(!is_settled);
            met.beside_a_gap += usize::from(!is_settled && gaps > 0);
            let (right, twin) = (seen(one.session()), seen(twin.session()));
            twin.assert_part_of(&right, &at);
            right.assert_told_in(&twin, &right, &at);
            continue;
        }
        match seen(twin.session()) == before {
            true => met.whole += 1,
            false => met.partly += 1,
        }
        if room < ROOMY {
            // What had no room is lost. The next call spends and refuses as if it were not.
            seen(twin.session()).assert_part_of(&before, &at);
        } else {
            assert!(seen(twin.session()) == before, "{}", at());
        }
    }
    twin.change_options(|o| o.held_ticks = u64::MAX);
    one.settle(&store).unwrap();
    twin.settle(&other).unwrap();
    let last = seen(one.session());
    assert!(last == seen(twin.session()));
    // Made again from the log alone, with the index if there is one.
    let mut db = Connection::open(&file).unwrap();
    let log = tables::load(&db.transaction().unwrap(), &repo.lineage(), NAME);
    let log = log.unwrap().unwrap();
    let index = is_indexed.then(|| indexes[0].clone().admit(&mut other).unwrap());
    let options = Options { index, ..LIMITS };
    let ops = Pupil::new(values);
    let made = log.evolution(ops, &Bits, &mut other, options, Budget::UNLIMITED);
    let mut made = made.unwrap();
    assert_eq!(made.session().is_indexed(), is_indexed);
    made.settle(&other).unwrap();
    assert!(last == seen(made.session()), "seed {seed}");
    if room == ROOMY {
        assert!(
            last == written_back(&mut repo, &mut db, values),
            "seed {seed}"
        );
    }
    met.learned += last
        .graphs
        .windows(2)
        .filter(|two| two[0] != two[1])
        .count();
    met.pending += last.pending();
}
/// Remove everything derived, open, settle, save and open again. What that shows
/// before anything is settled.
fn written_back(repo: &mut Repository, db: &mut Connection, values: u64) -> Seen {
    let lost = "DELETE FROM knotrail_tick; DELETE FROM knotrail_placed;
        DELETE FROM knotrail_result;";
    db.execute_batch(lost).unwrap();
    let open = |repo: &Repository, sessions: &Arc<Sessions<Bits>>| {
        let mut store = repo.load(Verify::OnRead).unwrap();
        let ops = Pupil::new(values);
        let opened = sessions.open_evolution(repo, NAME, ops, &mut store, LIMITS);
        (opened.unwrap().unwrap(), store)
    };
    let sessions = Arc::new(Sessions::of(repo, Bits, ROOMY).unwrap());
    let (mut e, store) = open(repo, &sessions);
    e.settle(&store).unwrap();
    sessions.save_evolution(repo, NAME, &mut e).unwrap();
    let (e, _) = open(repo, &sessions);
    seen(e.session())
}
const fn roomy(is_indexed: bool) -> Way {
    Way {
        room: ROOMY,
        is_indexed,
        is_limited: false,
    }
}
#[test]
fn an_evolution_that_is_opened_after_every_call_is_the_one_that_never_stopped() {
    let mut met = Met::default();
    (1..=16).for_each(|seed| history_of(seed, roomy(false), 40, &mut met));
    println!("{met:?}");
    assert!(met.refused > 60 && met.over_budget > 10, "{met:?}");
    assert!(met.learned > 60 && met.pending > 60, "{met:?}");
    assert!(met.whole == 16 * 40, "{met:?}");
}
/// Nobody is asked then when it opens, and every edit since is learned from the
/// commits.
#[test]
fn the_same_holds_if_it_is_opened_with_an_index() {
    let mut met = Met::default();
    (1..=16).for_each(|seed| history_of(seed, roomy(true), 40, &mut met));
    println!("{met:?}");
    assert!(met.whole == 16 * 40 && met.learned > 60, "{met:?}");
}
/// What was in doubt is written down with each save. So a call is charged for it after an
/// opening as if nothing had been dropped, whatever else has no row.
#[test]
fn a_limit_on_held_ticks_does_not_change_the_charge_after_an_opening() {
    let mut met = Met::default();
    let way = Way {
        is_limited: true,
        ..roomy(false)
    };
    (1..=48).for_each(|seed| history_of(seed, way, 40, &mut met));
    // What had no room is lost for good, also after more saves.
    for seed in 1..=8 {
        for room in [0, 2000, 20_000] {
            history_of(200 + seed, Way { room, ..way }, 30, &mut met);
        }
    }
    println!("{met:?}");
    assert!(met.over_budget > 30 && met.learned > 60, "{met:?}");
    assert!(met.in_doubt > 400 && met.beside_a_gap > 300, "{met:?}");
}
#[test]
fn the_same_holds_if_few_results_or_none_have_room() {
    let mut met = Met::default();
    for seed in 1..=4 {
        for room in [0, 300, 2000, 20_000] {
            let way = Way {
                room,
                is_indexed: seed % 2 == 0,
                is_limited: false,
            };
            history_of(100 + seed, way, 30, &mut met);
        }
    }
    println!("{met:?}");
    assert!(met.partly > 200, "{met:?}");
}
/// The learned graph of before is read in part when somebody compacts the
/// repository, and learned again afterwards. Its root is still there then.
#[test]
fn an_evolution_goes_back_to_a_graph_that_somebody_dropped() {
    let mut returned = 0;
    for value in 1..12 {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let first = commit(&store, &[], &base(0.0)).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let mut one = Evolution::new(Pupil::new(0), &graph, LIMITS).unwrap();
        for tick in 0..4 {
            let value = f64::from(tick) / 8.0;
            one.observe(&mut store, [(PROMPT, value), (WAITS, value)])
                .unwrap();
        }
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        sessions.save_evolution(&mut repo, NAME, &mut one).unwrap();
        let before = one.session().revision();
        let mut left = repo.load(Verify::OnRead).unwrap();
        let opened = sessions.open_evolution(&repo, NAME, Pupil::new(0), &mut left, LIMITS);
        let mut twin = opened.unwrap().unwrap();
        // Read some of it.
        twin.observe(&mut left, []).unwrap();
        one.observe(&mut store, []).unwrap();
        for value in [f64::from(value) / 8.0, 0.0] {
            one.intervene(&mut store, 0, PROMPT, Some(value)).unwrap();
            twin.intervene(&mut left, 0, PROMPT, Some(value)).unwrap();
            assert!(seen(one.session()) == seen(twin.session()), "{value}");
            sessions.save_evolution(&mut repo, NAME, &mut twin).unwrap();
            if value > 0.0 && twin.session().revision() != before {
                returned += 1;
                let mut other = Repository::open(&file, Durability::System).unwrap();
                let whole = other.load(Verify::Now).unwrap();
                other.compact(&whole, &[], 1 << 20).unwrap();
            }
        }
        // Nobody needs what was learned in between and dropped.
        let whole = repo.load(Verify::Now).unwrap();
        repo.compact(&whole, &[], 1 << 20).unwrap();
        // What was saved then is whole.
        let mut fresh = repo.load(Verify::Now).unwrap();
        let opened = sessions.open_evolution(&repo, NAME, Pupil::new(0), &mut fresh, LIMITS);
        assert!(seen(opened.unwrap().unwrap().session()) == seen(one.session()));
    }
    assert!(returned > 5, "{returned}");
}
