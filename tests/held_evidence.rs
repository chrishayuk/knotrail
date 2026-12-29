#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Evidence that is not in memory is read again from the log. One evolution keeps next
//! to none of what was saved and its twin keeps all. Nobody can tell them apart. If it
//! cannot be read, the call is refused, and nobody takes it for nothing observed.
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
use knotrail::{compute::*, ordered2::*, Error, Pin};
use learning::{base, LEARNED, LIMITS};
use logged::{seen, Bits, Pupil, PROMPT, WAITS};
use random::Random;
use rusqlite::Connection;
use scratch::Scratch;
use std::sync::Arc;

const NAMES: [&str; 2] = ["few", "all"];
const ROOM: u64 = 1 << 24;
const HISTORIES: u64 = 40;
const CALLS: usize = 45;

#[derive(Debug, Default)]
struct Met {
    accepted: usize,
    refused: usize,
    over_budget: usize,
    opened: usize,
    far_back: usize,
}
struct World {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    bases: [Pin; 3],
}
impl World {
    fn new() -> Self {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let bases = [0.0, 0.25, 1.5].map(|extra| {
            let first = commit(&store, &[], &base(extra)).unwrap();
            repo.publish(&format!("base {extra}"), &first, &[]).unwrap();
            first.admit(&mut store).unwrap()
        });
        Self {
            scratch,
            repo,
            store,
            bases,
        }
    }
    fn begin(&self, values: u64, options: Options) -> Evolution<Pupil> {
        let first = Graph::open(&self.store, self.bases[0]).unwrap();
        Evolution::new(Pupil::new(values), &first, options).unwrap()
    }
    fn sessions(&mut self) -> Arc<Sessions<Bits>> {
        Arc::new(Sessions::of(&mut self.repo, Bits, ROOM).unwrap())
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
}
#[test]
fn evidence_outside_memory_changes_no_answer_and_no_charge() {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.accepted > 800 && met.refused > 50, "{met:?}");
    assert!(met.over_budget > 30 && met.opened > 100, "{met:?}");
    assert!(met.far_back > 100, "{met:?}");
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xE1);
    let values = mix(seed);
    let mut world = World::new();
    let mut pair = [(); 2].map(|_| world.begin(values, LIMITS));
    for call in 0..CALLS {
        let at = || format!("seed {seed} call {call}");
        // None, one or two ticks, or some more.
        let few = [0, 0, 150, 1_000][r.next(4) as usize];
        pair[0].change_options(|o| o.held_evidence = few);
        // So that much is computed again, and needs old evidence for that.
        let held = [1, 3, u64::MAX][r.next(3) as usize];
        let evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize];
        let most = if r.next(6) == 0 { r.next(40) } else { u64::MAX };
        let ticks = pair[0].session().ticks();
        let (choice, tick, value) = (r.next(18), r.next(ticks + 1), r.number());
        let node = [1 + r.next(8), LEARNED + r.next(9)][usize::from(r.next(4) == 0)];
        let waits = (r.next(3) > 0).then(|| (WAITS, r.number()));
        let to = world.bases[r.next(3) as usize];
        let store = &mut world.store;
        let ends = pair.each_mut().map(|e| {
            e.change_options(|o| {
                (o.held_ticks, o.evaluation) = (held, evaluation);
                o.budget.logical.operations = most;
            });
            let judged = PROMPT + node % 2;
            let done = match choice {
                0..=6 => e.observe(store, [(PROMPT, value)].into_iter().chain(waits)),
                7..=9 => e.intervene(store, tick, node, Some(value)),
                10 | 11 => e.intervene(store, tick, node, None),
                12 | 13 => e.withdraw(store, tick, judged),
                14 => e.reinstate(store, tick, judged),
                15 | 16 => e.rebase(store, to),
                _ => e.probe(|probe| {
                    _ = probe.intervene(store, tick, node, Some(value));
                    probe.observe(store, [(PROMPT, value)])
                }),
            };
            let spent = e.session().spent();
            e.change_options(|o| o.budget = Budget::UNLIMITED);
            let commits =
                |evolved: Evolved| Vec::from_iter(evolved.commits.iter().map(Commit::pin));
            (format!("{:?}", done.map(commits)), spent)
        });
        let [(one, spent), (other, spent_there)] = ends;
        assert_eq!(one, other, "{}", at());
        assert_eq!(spent.logical, spent_there.logical, "{}", at());
        assert_eq!(spent.restoring, spent_there.restoring, "{}", at());
        met.over_budget += usize::from(one.contains("Budget"));
        match one.starts_with("Ok") {
            true => met.accepted += 1,
            false => met.refused += 1,
        }
        met.far_back += usize::from(choice >= 7 && tick + 5 < ticks);
        // Both list all that was observed, which reads everything again.
        assert!(
            seen(pair[0].session()) == seen(pair[1].session()),
            "{}",
            at()
        );
        if r.next(3) > 0 {
            let sessions = world.sessions();
            for (name, e) in NAMES.iter().zip(&mut pair) {
                sessions.save_evolution(&mut world.repo, name, e).unwrap();
            }
            if r.next(4) == 0 {
                met.opened += 1;
                let limits = [few, usize::MAX];
                pair = [0, 1].map(|n| {
                    let options = Options {
                        held_evidence: limits[n],
                        ..LIMITS
                    };
                    let (ops, store) = (Pupil::new(values), &mut world.store);
                    let opened =
                        sessions.open_evolution(&world.repo, NAMES[n], ops, store, options);
                    opened.unwrap().unwrap()
                });
            }
        }
    }
    let ends = pair.each_mut().map(|e| {
        e.change_options(|o| o.held_ticks = u64::MAX);
        e.settle(&world.store).unwrap();
        seen(e.session())
    });
    assert!(ends[0] == ends[1], "seed {seed}");
    // The logs say the same, apart from the name of each.
    let mut db = world.db();
    let logs = NAMES.map(|name| {
        let log = tables::load(&db.transaction().unwrap(), &world.repo.lineage(), name);
        let log = log.unwrap();
        log.map(|log| Vec::from_iter(log.entries()[1..].iter().map(|e| e.as_bytes().to_vec())))
    });
    assert!(logs[0] == logs[1], "seed {seed}");
}
/// Whatever happens to an entry, whoever needs it is refused by name. The session is as
/// it was, and goes on once the entry is back.
#[test]
fn evidence_that_cannot_be_read_refuses_the_call_and_nothing_else() {
    let mut world = World::new();
    let options = Options {
        held_evidence: 0,
        held_ticks: 1,
        ..LIMITS
    };
    let (mut e, mut twin) = (world.begin(3, options), world.begin(3, LIMITS));
    for tick in 0..12 {
        for e in [&mut e, &mut twin] {
            let given = [(PROMPT, tick as f64), (WAITS, 0.5)];
            e.observe(&mut world.store, given).unwrap();
        }
    }
    let sessions = world.sessions();
    sessions
        .save_evolution(&mut world.repo, "few", &mut e)
        .unwrap();
    // Another session with the same evidence, and one with other evidence.
    let mut others = world.begin(3, LIMITS);
    others.observe(&mut world.store, [(PROMPT, 9.0)]).unwrap();
    sessions
        .save_evolution(&mut world.repo, "other", &mut others)
        .unwrap();
    let db = world.db();
    db.execute_batch("CREATE TEMP TABLE was AS SELECT * FROM knotrail_log")
        .unwrap();
    let here = "session=(SELECT id FROM knotrail_session WHERE name='few')";
    let there = "session=(SELECT id FROM knotrail_session WHERE name='other')";
    let whole = e.session().last_save();
    for damage in [
        format!("DELETE FROM knotrail_log WHERE {here} AND number=1"),
        format!("UPDATE knotrail_log SET entry=x'00' WHERE {here} AND number=1"),
        format!("UPDATE knotrail_log SET digest=zeroblob(32) WHERE {here} AND number=0"),
        // Whole by itself, and of another session.
        format!(
            "UPDATE knotrail_log SET (entry,digest)=(SELECT entry,digest FROM knotrail_log
             WHERE {there} AND number=1) WHERE {here} AND number=1"
        ),
        // The entry of another tick.
        format!(
            "UPDATE knotrail_log SET (entry,digest)=(SELECT entry,digest FROM was
             WHERE {here} AND number=2) WHERE {here} AND number=1"
        ),
    ] {
        assert_eq!(db.execute(&damage, []).unwrap(), 1, "{damage}");
        let refused = e.withdraw(&mut world.store, 0, PROMPT);
        assert!(
            matches!(refused, Err(Refusal::Graph(Error::Damaged))),
            "{damage} {refused:?}"
        );
        let mut all = e.session().observed(PROMPT);
        assert!(matches!(all.next(), Some(Err(Error::Damaged))), "{damage}");
        // The next entry is checked with the digest of this one, so it can be refused
        // too. All others are still there.
        assert_eq!(all.skip(1).filter(Result::is_ok).count(), 10, "{damage}");
        assert_eq!((e.session().unsaved(), e.session().last_save()), (0, whole));
        db.execute_batch("DELETE FROM knotrail_log; INSERT INTO knotrail_log SELECT * FROM was")
            .unwrap();
        let told = |e: &Evolution<Pupil>| {
            let all = e
                .session()
                .observed(PROMPT)
                .chain(e.session().observed(WAITS));
            Vec::from_iter(all.map(Result::unwrap))
        };
        assert_eq!(told(&e), told(&twin));
    }
    for e in [&mut e, &mut twin] {
        e.withdraw(&mut world.store, 0, PROMPT).unwrap();
        e.change_options(|o| o.held_ticks = u64::MAX);
        e.settle(&world.store).unwrap();
    }
    assert!(seen(e.session()) == seen(twin.session()));
}
/// A log that cannot be read just now is not a damaged one, and nobody takes it for ticks at
/// which nothing was observed. The session goes on once it can be read.
#[test]
fn a_log_that_cannot_be_read_now_is_unread_and_not_damaged() {
    let mut world = World::new();
    let options = Options {
        held_evidence: 0,
        held_ticks: 1,
        ..LIMITS
    };
    let (mut e, mut twin) = (world.begin(3, options), world.begin(3, LIMITS));
    for tick in 0..6 {
        for e in [&mut e, &mut twin] {
            let given = [(PROMPT, tick as f64), (WAITS, 0.5)];
            e.observe(&mut world.store, given).unwrap();
        }
    }
    let sessions = world.sessions();
    sessions
        .save_evolution(&mut world.repo, "few", &mut e)
        .unwrap();
    let whole = e.session().last_save();
    let db = world.db();
    let away = "ALTER TABLE knotrail_log RENAME TO away;";
    // The first fails before it looks for the entry, and the second when it reads it.
    let too_large = "CREATE VIEW knotrail_log AS SELECT session, number, digest,
         abs(-9223372036854775807 - 1) AS entry FROM away;";
    for view in ["", too_large] {
        db.execute_batch(&format!("{away}{view}")).unwrap();
        let refused = e.withdraw(&mut world.store, 0, PROMPT);
        assert!(
            matches!(refused, Err(Refusal::Graph(Error::Unread))),
            "{refused:?}"
        );
        let all: Vec<_> = e.session().observed(PROMPT).collect();
        assert_eq!(all.len(), 6);
        let is_unread = |o: &Result<Observed<f64>, Error>| matches!(o, Err(Error::Unread));
        assert!(all.iter().all(is_unread), "{all:?}");
        assert_eq!((e.session().unsaved(), e.session().last_save()), (0, whole));
        let back = "DROP VIEW IF EXISTS knotrail_log; ALTER TABLE away RENAME TO knotrail_log";
        db.execute_batch(back).unwrap();
        assert!(e.session().observed(PROMPT).all(|o| o.is_ok()));
    }
    for e in [&mut e, &mut twin] {
        e.withdraw(&mut world.store, 0, PROMPT).unwrap();
        e.change_options(|o| o.held_ticks = u64::MAX);
        e.settle(&world.store).unwrap();
    }
    assert!(seen(e.session()) == seen(twin.session()));
}
/// The file was put back to an earlier copy, and somebody else went on from there. That
/// log is whole, has the same beginning and says something else about the same ticks.
#[test]
fn another_log_of_the_same_session_is_not_taken_for_its_own() {
    let mut world = World::new();
    let copy = world.scratch.0.join("copy");
    let options = Options {
        held_evidence: 0,
        ..LIMITS
    };
    // The tables are there before, so that both have the same beginning.
    let sessions = world.sessions();
    world
        .db()
        .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
        .unwrap();
    let mut elsewhere = Repository::open(&copy, Durability::System).unwrap();
    let there = Arc::new(Sessions::of(&mut elsewhere, Bits, ROOM).unwrap());
    let (mut e, mut other) = (world.begin(3, options.clone()), world.begin(3, options));
    for tick in 0..4 {
        let value = tick as f64;
        e.observe(&mut world.store, [(PROMPT, value)]).unwrap();
        other
            .observe(&mut world.store, [(PROMPT, value + 1.0)])
            .unwrap();
    }
    sessions
        .save_evolution(&mut world.repo, "few", &mut e)
        .unwrap();
    there
        .save_evolution(&mut elsewhere, "few", &mut other)
        .unwrap();
    let db = world.db();
    let digests = |table: &str| -> Vec<Pin> {
        let sql = format!("SELECT digest FROM {table} ORDER BY number");
        let mut all = db.prepare(&sql).unwrap();
        let all = all.query_map([], |r| r.get(0)).unwrap();
        all.map(Result::unwrap).collect()
    };
    db.execute("ATTACH ?1 AS copy", [copy.to_str().unwrap()])
        .unwrap();
    let (mine, others) = (digests("main.knotrail_log"), digests("copy.knotrail_log"));
    assert_eq!((mine[0], mine.len()), (others[0], others.len()));
    assert!((1..mine.len()).all(|n| mine[n] != others[n]));
    let exchange = "UPDATE main.knotrail_log SET (entry,digest)=(SELECT entry,digest
        FROM copy.knotrail_log c WHERE c.number=main.knotrail_log.number)";
    db.execute(exchange, []).unwrap();
    let all: Vec<_> = e.session().observed(PROMPT).collect();
    assert_eq!(all.len(), 4);
    assert!(
        all.iter().all(|o| matches!(o, Err(Error::Damaged))),
        "{all:?}"
    );
    let refused = e.withdraw(&mut world.store, 1, PROMPT);
    assert!(matches!(refused, Err(Refusal::Graph(Error::Damaged))));
}
