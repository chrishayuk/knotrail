#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Opening within limits on memory changes no answer, no charge and no refusal. One
//! evolution is opened with limits and its twin without, again and again, from files that
//! were saved with and without limits. Whatever is damaged is refused for both alike, or
//! computed again.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
#[allow(dead_code)]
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
use logged::{seen, Bits, Pupil, PROMPT, WAITS};
use random::Random;
use rusqlite::Connection;
use scratch::Scratch;
use std::{fs, path::Path, sync::Arc};

const NAMES: [&str; 2] = ["few", "all"];
const ROOM: u64 = 1 << 24;
const HISTORIES: u64 = 40;
const ROUNDS: usize = 8;

#[derive(Debug, Default)]
struct Met {
    opened: usize,
    refused: usize,
    lost: usize,
    checkpoints: usize,
    from_whole: usize,
}
/// Opens with these limits, in a store that has read nothing yet.
fn open(
    repo: &Repository,
    sessions: &Arc<Sessions<Bits>>,
    name: &str,
    values: u64,
    (held_ticks, held_evidence): (u64, usize),
) -> Result<(Store<'static>, Evolution<Pupil>), String> {
    let mut store = repo.load(Verify::OnRead).unwrap();
    let options = Options {
        held_ticks,
        held_evidence,
        ..LIMITS
    };
    let opened = sessions.open_evolution(repo, name, Pupil::new(values), &mut store, options);
    let opened = opened.map_err(|refused| format!("{refused:?}"))?;
    Ok((store, opened.expect("it was saved")))
}
/// All that holds once everything was asked for.
fn everything(store: &Store<'_>, e: &mut Evolution<Pupil>) -> logged::Seen {
    e.change_options(|o| o.held_ticks = u64::MAX);
    e.settle(store).unwrap();
    // It leaves what is lost before a checkpoint.
    let ticks = e.session().ticks();
    for (tick, id) in (0..ticks).flat_map(|t| (0..=2 * LEARNED + 9).map(move |id| (t, id))) {
        if matches!(e.session().status(tick, id), Some(Status::Lost)) {
            e.demand(store, tick, [id]).unwrap();
        }
    }
    seen(e.session())
}
/// All but the charge, so no call has a budget here.
#[test]
fn limits_at_opening_change_no_answer() {
    compare(false);
}
#[test]
fn limits_at_opening_change_no_answer_and_no_charge() {
    compare(true);
}
fn compare(is_charge_compared: bool) {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, is_charge_compared, &mut met);
    }
    println!("{met:?}");
    assert!(met.opened > 200 && met.refused > 50, "{met:?}");
    assert!(met.lost > 200 && met.checkpoints > 20, "{met:?}");
    assert!(met.from_whole > 50, "{met:?}");
}
fn history_of(seed: u64, is_charge_compared: bool, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x0B);
    let values = mix(seed);
    let scratch = Scratch::new();
    let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
    let bases = [0.0, 0.25, 1.5].map(|extra| {
        let first = commit(&Store::new(), &[], &base(extra)).unwrap();
        repo.publish(&format!("base {extra}"), &first, &[]).unwrap();
        first.pin()
    });
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
    let mut pair = [(); 2].map(|_| {
        let store = repo.load(Verify::OnRead).unwrap();
        let first = Graph::open(&store, bases[0]).unwrap();
        let e = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
        (store, e)
    });
    for round in 0..ROUNDS {
        // Then something is in doubt when it is saved, and not lost.
        let evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize];
        for (_, e) in &mut pair {
            e.change_options(|o| o.evaluation = evaluation);
        }
        for call in 0..6 {
            let at = || format!("seed {seed} round {round} call {call}");
            let most = if r.next(6) == 0 { r.next(40) } else { u64::MAX };
            let most = if is_charge_compared { most } else { u64::MAX };
            let ticks = pair[0].1.session().ticks();
            let (choice, tick, value) = (r.next(18), r.next(ticks + 1), r.number());
            let node = [1 + r.next(8), LEARNED + r.next(9)][usize::from(r.next(4) == 0)];
            let waits = (r.next(3) > 0).then(|| (WAITS, r.number()));
            let to = bases[r.next(3) as usize];
            let ends = pair.each_mut().map(|(store, e)| {
                e.change_options(|o| o.budget.logical.operations = most);
                let judged = PROMPT + node % 2;
                let done = match choice {
                    0..=7 => e.observe(store, [(PROMPT, value)].into_iter().chain(waits)),
                    8..=10 => e.intervene(store, tick, node, Some(value)),
                    11 => e.intervene(store, tick, node, None),
                    12 | 13 => e.withdraw(store, tick, judged),
                    14 => e.reinstate(store, tick, judged),
                    15 => e.rebase(store, to),
                    // Asks for something in the past, which is charged unless it was lost.
                    _ if tick < ticks => {
                        let done = e.demand(store, tick, [PROMPT + node % 8]);
                        let spent = e.session().spent();
                        e.change_options(|o| o.budget = Budget::UNLIMITED);
                        return (format!("{:?}", done.map(|_| ())), spent.logical);
                    }
                    _ => e.observe(store, [(PROMPT, value)]),
                };
                let spent = e.session().spent();
                e.change_options(|o| o.budget = Budget::UNLIMITED);
                let commits =
                    |evolved: Evolved| Vec::from_iter(evolved.commits.iter().map(Commit::pin));
                (format!("{:?}", done.map(commits)), spent.logical)
            });
            assert_eq!(ends[0].0, ends[1].0, "{}", at());
            // Refused for the same budgets and charged the same once one is enough. What a
            // refused call had spent by then can differ: work is charged one wave at a
            // time, a wave that does not fit is not counted, and one that waits for
            // something lost to be restored can come a wave later.
            if is_charge_compared && ends[0].0.contains("Budget") {
                assert!(ends.iter().all(|(_, spent)| spent.operations <= most));
            } else if is_charge_compared {
                assert_eq!(ends[0].1, ends[1].1, "{}", at());
            }
            met.refused += usize::from(ends[0].0.starts_with("Err"));
        }
        let at = || format!("seed {seed} round {round}");
        // Then the rows say that nothing is lost.
        let is_whole = r.next(2) == 0;
        for (name, (store, e)) in NAMES.iter().zip(&mut pair) {
            if is_whole {
                e.change_options(|o| o.held_ticks = u64::MAX);
                e.settle(store).unwrap();
            }
            sessions.save_evolution(&mut repo, name, e).unwrap();
        }
        met.from_whole += usize::from(is_whole);
        // Nothing can be a checkpoint before the first tick.
        if r.next(4) == 0 && pair[0].1.session().ticks() > 0 {
            met.checkpoints += 1;
            for (name, (store, e)) in NAMES.iter().zip(&mut pair) {
                let made = e.checkpoint(store, &Bits).unwrap();
                sessions
                    .save_evolution_checkpoint(&mut repo, name, e, &made)
                    .unwrap();
                let log = sessions.log(&repo, name).unwrap().unwrap();
                let mut again = repo.load(Verify::OnRead).unwrap();
                let entry = log.entries().last().unwrap().number();
                let ops = Pupil::new(values);
                let receipt = log
                    .verify_evolution(entry, ops, &Bits, &mut again, LIMITS, Budget::UNLIMITED)
                    .unwrap();
                assert!(e.admit(&receipt).unwrap(), "{}", at());
                sessions.save_evolution(&mut repo, name, e).unwrap();
            }
        }
        let few = (r.next(5), [0, 150, 1_000][r.next(3) as usize]);
        let limits = [few, (u64::MAX, usize::MAX)];
        pair = [0, 1].map(|n| open(&repo, &sessions, NAMES[n], values, limits[n]).unwrap());
        met.opened += 1;
        // What one shows is right, and the other shows all that was saved.
        let [(_, few), (_, all)] = &pair;
        let ticks = few.session().ticks();
        let is_lost = |tick| {
            let status = few.session().status(tick, PROMPT);
            matches!(status, Some(Status::Lost))
        };
        met.lost += (0..ticks).filter(|tick| is_lost(*tick)).count();
        assert_eq!(ticks, all.session().ticks(), "{}", at());
        for tick in 0..ticks {
            let on = |e: &Evolution<Pupil>| e.session().revision_at(tick);
            assert_eq!(on(few), on(all), "{} tick {tick}", at());
        }
    }
    let ends = pair.each_mut().map(|(store, e)| everything(store, e));
    let at = || format!("seed {seed}");
    // One that was opened can call an occurrence lost that the graph of that tick never
    // had, so only what each shows is compared.
    ends[0].assert_part_of(&ends[1], &at);
    ends[1].assert_part_of(&ends[0], &at);
    let db = &mut Connection::open(scratch.0.join("graph")).unwrap();
    let logs: [Vec<Vec<u8>>; 2] = NAMES.map(|name| {
        let log = tables::load(&db.transaction().unwrap(), &repo.lineage(), name);
        let log = log.unwrap().unwrap();
        // A checkpoint names the log that it stands on, and that has its own name.
        let is_same = |e: &&Entry| !matches!(e.kind(), Kind::Checkpoint | Kind::Verified);
        let entries = log.entries()[1..].iter().filter(is_same);
        Vec::from_iter(entries.map(|e| e.as_bytes().to_vec()))
    });
    assert!(logs[0] == logs[1], "seed {seed}");
}
fn copy(from: &Path, to: &Path) {
    _ = fs::remove_file(to);
    let db = Connection::open(from).unwrap();
    db.execute("VACUUM INTO ?1", [to.to_str().unwrap()])
        .unwrap();
}
/// Each damage alone and each two of them together. With limits the same is refused with
/// the same words as without, and otherwise everything can still be computed.
#[test]
fn what_is_damaged_is_refused_alike_with_and_without_limits() {
    const VALUES: u64 = 3;
    const TICKS: u64 = 12;
    let scratch = Scratch::new();
    let (whole, broken) = (scratch.0.join("whole"), scratch.0.join("broken"));
    let mut repo = Repository::create(&whole, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
    let start = Graph::open(&store, first.pin()).unwrap();
    let mut e = Evolution::new(Pupil::new(VALUES), &start, LIMITS).unwrap();
    for tick in 0..TICKS {
        let given = [(PROMPT, tick as f64), (WAITS, 0.5)];
        e.observe(&mut store, given).unwrap();
        if tick == TICKS / 2 {
            e.intervene(&mut store, 1, PROMPT, Some(4.0)).unwrap();
        }
    }
    e.settle(&store).unwrap();
    sessions.save_evolution(&mut repo, "few", &mut e).unwrap();
    let right = seen(e.session());
    let damages = [
        "DELETE FROM knotrail_log WHERE number=2",
        "UPDATE knotrail_log SET entry=x'00' WHERE number=3",
        "UPDATE knotrail_log SET digest=zeroblob(32) WHERE number=4",
        "UPDATE knotrail_log SET (entry,digest)=(SELECT entry,digest FROM knotrail_log
         WHERE number=6) WHERE number=5",
        "DELETE FROM knotrail_log WHERE number=(SELECT max(number) FROM knotrail_log)",
        "DELETE FROM knotrail_tick WHERE tick=1",
        "UPDATE knotrail_tick SET digest=zeroblob(32) WHERE tick=10",
        "DELETE FROM knotrail_placed WHERE node=1 AND first=0",
        "DELETE FROM knotrail_placed WHERE node=1 AND first=11",
        "UPDATE knotrail_placed SET digest=zeroblob(32) WHERE node=1 AND first=0",
        "UPDATE knotrail_placed SET digest=zeroblob(32) WHERE node=1 AND first=11",
        "UPDATE knotrail_result SET digest=zeroblob(32)",
        "DELETE FROM knotrail_result WHERE number%3=0",
    ];
    let (mut refused, mut opened) = (0, 0);
    for (n, one) in damages.iter().enumerate() {
        for other in &damages[n..] {
            copy(&whole, &broken);
            let db = Connection::open(&broken).unwrap();
            for sql in [one, other] {
                // The first can leave nothing for the second.
                db.execute(sql, []).unwrap_or_else(|e| panic!("{sql}: {e}"));
            }
            drop(db);
            let at = format!("{one} and {other}");
            let ends = [(2, 0), (u64::MAX, usize::MAX)].map(|limits| {
                let mut repo = Repository::open(&broken, Durability::System).unwrap();
                let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
                let (store, mut e) = open(&repo, &sessions, "few", VALUES, limits)?;
                Ok::<_, String>(everything(&store, &mut e))
            });
            match &ends {
                [Err(few), Err(all)] => {
                    assert_eq!(few, all, "{at}");
                    refused += 1;
                }
                [Ok(few), Ok(all)] => {
                    assert!(few == &right && all == &right, "{at}");
                    opened += 1;
                }
                other => panic!("{at}: {:?}", other.each_ref().map(Result::is_ok)),
            }
        }
    }
    println!("{refused} refused, {opened} opened");
    assert!(refused > 40 && opened > 20, "{refused} {opened}");
}
/// The use that reads back the furthest is gone after an edit. The rows were still saved
/// with a delay that is at least as long, so nothing is missing for what comes next.
#[test]
fn a_delay_that_became_shorter_costs_nothing_at_opening() {
    let scratch = Scratch::new();
    let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let shorter = learning::body("Sum", 0.5);
    let edits = [Edit::PutNode(8, shorter), Edit::SetRow(8, vec![])];
    let second = commit(&store, &[first.pin()], &edits).unwrap();
    repo.publish("base", &second, &[]).unwrap();
    let second: Pin = second.admit(&mut store).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
    let mut pair = [(); 2].map(|_| {
        let start = Graph::open(&store, first.pin()).unwrap();
        Evolution::new(Pupil::new(3), &start, LIMITS).unwrap()
    });
    for (name, e) in NAMES.iter().zip(&mut pair) {
        for tick in 0..8 {
            if tick == 4 {
                e.rebase(&mut store, second).unwrap();
            }
            let given = [(PROMPT, tick as f64), (WAITS, 0.5)];
            e.observe(&mut store, given).unwrap();
        }
        e.settle(&store).unwrap();
        sessions.save_evolution(&mut repo, name, e).unwrap();
    }
    let limits = [(1, 0), (u64::MAX, usize::MAX)];
    let ends = [0, 1].map(|n| {
        let (mut store, mut e) = open(&repo, &sessions, NAMES[n], 3, limits[n]).unwrap();
        e.observe(&mut store, [(PROMPT, 9.0), (WAITS, 0.5)])
            .unwrap();
        let spent = e.session().spent();
        (spent.logical, spent.restoring, everything(&store, &mut e))
    });
    assert!(ends[0] == ends[1], "{:?} {:?}", ends[0].1, ends[1].1);
}
