#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Graph history that is not in memory is read again from the repository. One evolution
//! keeps next to none of it and its twin keeps all. Nobody can tell them apart. If the
//! repository lost what went, whoever needs it is refused, and a save writes nothing.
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

const NAME: &str = "pupil";
const ROOM: u64 = 1 << 24;
const HISTORIES: u64 = 40;
const CALLS: usize = 45;

struct World {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    bases: [Pin; 3],
    evolution: Evolution<Pupil>,
}
impl World {
    /// With a store that reads from the repository, or one that has all in memory.
    fn new(values: u64, reads: bool) -> Self {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let bases = [0.0, 0.25, 1.5].map(|extra| {
            let first = commit(&store, &[], &base(extra)).unwrap();
            repo.publish(&format!("base {extra}"), &first, &[]).unwrap();
            first.admit(&mut store).unwrap()
        });
        if reads {
            store = repo.load(Verify::OnRead).unwrap();
        }
        let first = Graph::open(&store, bases[0]).unwrap();
        let evolution = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
        Self {
            scratch,
            repo,
            store,
            bases,
            evolution,
        }
    }
    fn sessions(&mut self) -> Arc<Sessions<Bits>> {
        Arc::new(Sessions::of(&mut self.repo, Bits, ROOM).unwrap())
    }
    fn save(&mut self) -> Result<(), String> {
        let sessions = self.sessions();
        let saved = sessions.save_evolution(&mut self.repo, NAME, &mut self.evolution);
        saved.map(drop).map_err(|why| format!("{why:?}"))
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    /// Every row of every table.
    fn rows(&self) -> Vec<String> {
        let db = self.db();
        let mut out = vec![];
        for table in tables_of(&db) {
            let mut all = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = all.column_count();
            let mut rows = all.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                let row = (0..columns).map(|i| format!("{:?}", row.get_ref(i).unwrap()));
                out.push(format!("{table} {}", row.collect::<Vec<_>>().join(" ")));
            }
        }
        out
    }
}
fn tables_of(db: &Connection) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'";
    let mut all = db.prepare(sql).unwrap();
    let all = all.query_map([], |r| r.get(0)).unwrap();
    all.map(Result::unwrap).collect()
}
#[derive(Debug, Default)]
struct Met {
    accepted: usize,
    refused: usize,
    opened: usize,
    far_back: usize,
    smaller: usize,
}
#[test]
fn graph_history_outside_memory_changes_no_answer_and_no_charge() {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.accepted > 800 && met.refused > 50, "{met:?}");
    assert!(met.opened > 100 && met.far_back > 100, "{met:?}");
    assert!(met.smaller > 400, "{met:?}");
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x6A);
    let values = mix(seed);
    let mut pair = [true, false].map(|reads| World::new(values, reads));
    for call in 0..CALLS {
        let at = || format!("seed {seed} call {call}");
        let few = [0, 0, 4_000, 30_000][r.next(4) as usize];
        pair[0].store.hold_at_most(few);
        // So that old graphs are needed again.
        let held = [1, 3, u64::MAX][r.next(3) as usize];
        let ticks = pair[0].evolution.session().ticks();
        let (choice, tick, value) = (r.next(18), r.next(ticks + 1), r.number());
        let node = [1 + r.next(8), LEARNED + r.next(9)][usize::from(r.next(4) == 0)];
        let waits = (r.next(3) > 0).then(|| (WAITS, r.number()));
        let to = r.next(3) as usize;
        let ends = pair.each_mut().map(|world| {
            let (e, store) = (&mut world.evolution, &mut world.store);
            e.change_options(|o| o.held_ticks = held);
            let judged = PROMPT + node % 2;
            let done = match choice {
                0..=6 => e.observe(store, [(PROMPT, value)].into_iter().chain(waits)),
                7..=9 => e.intervene(store, tick, node, Some(value)),
                10 | 11 => e.intervene(store, tick, node, None),
                12 | 13 => e.withdraw(store, tick, judged),
                14 => e.reinstate(store, tick, judged),
                15 | 16 => e.rebase(store, world.bases[to]),
                _ => e.probe(|probe| {
                    _ = probe.intervene(store, tick, node, Some(value));
                    probe.observe(store, [(PROMPT, value)])
                }),
            };
            let commits =
                |evolved: Evolved| Vec::from_iter(evolved.commits.iter().map(Commit::pin));
            let spent = e.session().spent();
            (
                format!("{:?}", done.map(commits)),
                spent.logical,
                spent.restoring,
            )
        });
        assert_eq!(ends[0], ends[1], "{}", at());
        match ends[0].0.starts_with("Ok") {
            true => met.accepted += 1,
            false => met.refused += 1,
        }
        met.far_back += usize::from(choice >= 7 && tick + 5 < ticks);
        let [here, there] = pair.each_ref().map(|w| seen(w.evolution.session()));
        assert!(here == there, "{}", at());
        if r.next(3) > 0 {
            pair.iter_mut().for_each(|world| world.save().unwrap());
            pair[0].store.hold_at_most(few);
            let [here, there] = pair.each_ref().map(|world| world.store.in_memory());
            met.smaller += usize::from(here * 2 < there);
            if r.next(4) == 0 {
                met.opened += 1;
                for world in &mut pair {
                    let sessions = world.sessions();
                    let (ops, store) = (Pupil::new(values), &mut world.store);
                    let opened = sessions.open_evolution(&world.repo, NAME, ops, store, LIMITS);
                    world.evolution = opened.unwrap().unwrap();
                }
            }
        }
    }
    let [here, there] = pair.each_mut().map(|world| {
        world.evolution.change_options(|o| o.held_ticks = u64::MAX);
        world.evolution.settle(&world.store).unwrap();
        seen(world.evolution.session())
    });
    assert!(here == there, "seed {seed}");
}
/// The file is put back to an earlier copy after graphs went from memory. What it lacks
/// is refused, a save leaves the file alone, and the session goes on as soon as the
/// later file is back.
#[test]
fn an_older_copy_of_the_repository_is_refused_and_left_alone() {
    let (mut world, mut twin) = (World::new(3, true), World::new(3, false));
    let learn = |world: &mut World, ticks: std::ops::Range<u64>| {
        for tick in ticks {
            let given = [(PROMPT, tick as f64 + 0.5), (WAITS, 0.25)];
            world.evolution.observe(&mut world.store, given).unwrap();
        }
    };
    let copy = |world: &World, name: &str| {
        let to = world.scratch.0.join(name);
        let sql = "VACUUM INTO ?1";
        world.db().execute(sql, [to.to_str().unwrap()]).unwrap();
    };
    let put_back = |world: &World, name: &str| {
        let (db, from) = (world.db(), world.scratch.0.join(name));
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute("ATTACH ?1 AS copy", [from.to_str().unwrap()])
            .unwrap();
        let tables = tables_of(&db).into_iter();
        let sql = tables
            .map(|t| format!("DELETE FROM main.{t}; INSERT INTO main.{t} SELECT * FROM copy.{t};"));
        let sql = Vec::from_iter(sql).concat();
        db.execute_batch(&format!("BEGIN; {sql} COMMIT;")).unwrap();
    };
    for world in [&mut world, &mut twin] {
        learn(world, 0..4);
        world.save().unwrap();
    }
    copy(&world, "older");
    for world in [&mut world, &mut twin] {
        learn(world, 4..12);
        world.save().unwrap();
    }
    copy(&world, "later");
    world.store.hold_at_most(0);
    assert_eq!(world.store.in_memory(), 0);
    let whole = seen(world.evolution.session());

    put_back(&world, "older");
    let before = world.rows();
    let gone = world.evolution.session().revision_at(8).unwrap();
    let missing = Graph::open(&world.store, gone).map(|_| ());
    assert!(matches!(missing, Err(Error::Missing)), "{missing:?}");
    let refused = world
        .evolution
        .observe(&mut world.store, [(PROMPT, 1.0)])
        .map(|_| ());
    assert!(
        matches!(refused, Err(Refusal::Graph(Error::Incomplete))),
        "{refused:?}"
    );
    for _ in 0..2 {
        let refused = world.save().unwrap_err();
        // It names a graph that the session rests on and the file lacks.
        assert!(refused.starts_with("Unpublished"), "{refused}");
    }
    assert_eq!(world.rows(), before);
    assert!(seen(world.evolution.session()) == whole);

    put_back(&world, "later");
    for world in [&mut world, &mut twin] {
        learn(world, 12..15);
        world
            .evolution
            .withdraw(&mut world.store, 2, PROMPT)
            .unwrap();
        world.save().unwrap();
        world.evolution.settle(&world.store).unwrap();
    }
    assert!(seen(world.evolution.session()) == seen(twin.evolution.session()));
}
/// The file cannot be read for a while. Nothing goes from memory then, since nobody knows
/// that it could be read again. What went before is unread, and neither missing nor
/// damaged. Whoever needs it is refused, a save writes nothing, and the evolution goes on
/// as soon as the file can be read.
#[test]
fn a_repository_that_cannot_be_read_is_neither_empty_nor_damaged() {
    let (mut world, mut twin) = (World::new(3, true), World::new(3, false));
    for world in [&mut world, &mut twin] {
        for tick in 0..8 {
            let given = [(PROMPT, f64::from(tick) + 0.5), (WAITS, 0.25)];
            world.evolution.observe(&mut world.store, given).unwrap();
        }
        world.save().unwrap();
    }
    let learned: Vec<Pin> = (1..8)
        .map(|tick| world.evolution.session().revision_at(tick).unwrap())
        .collect();
    let whole = seen(world.evolution.session());
    let db = world.db();
    let (away, back) = (
        "ALTER TABLE knotrail_segment RENAME TO away",
        "ALTER TABLE away RENAME TO knotrail_segment",
    );

    db.execute_batch(away).unwrap();
    world.store.hold_at_most(0);
    assert!(world.store.in_memory() > 0);
    for pin in &learned {
        let kept = Graph::open(&world.store, *pin).map(drop);
        assert_eq!(kept, Ok(()));
    }
    db.execute_batch(back).unwrap();
    world.store.hold_at_most(0);
    assert_eq!(world.store.in_memory(), 0);

    db.execute_batch(away).unwrap();
    let before = world.rows();
    for _ in 0..2 {
        for pin in &learned {
            let unread = Graph::open(&world.store, *pin).map(drop);
            assert_eq!(unread, Err(Error::Unread));
        }
        let (first, last) = (learned[0], learned[learned.len() - 1]);
        let merged = merge(&world.store, first, last, 100).map(drop);
        assert_eq!(merged, Err(Error::Unread));
        let taken_back = revert(&world.store, last, first, 100).map(drop);
        assert_eq!(taken_back, Err(Error::Unread));
        let refused = world
            .evolution
            .observe(&mut world.store, [(PROMPT, 1.0)])
            .map(drop);
        assert!(
            matches!(refused, Err(Refusal::Graph(Error::Unread))),
            "{refused:?}"
        );
        assert!(seen(world.evolution.session()) == whole);
    }
    assert_eq!(world.rows(), before);

    db.execute_batch(back).unwrap();
    for world in [&mut world, &mut twin] {
        let given = [(PROMPT, 1.0), (WAITS, 0.25)];
        world.evolution.observe(&mut world.store, given).unwrap();
        world
            .evolution
            .withdraw(&mut world.store, 2, PROMPT)
            .unwrap();
        world.save().unwrap();
        world.evolution.settle(&world.store).unwrap();
    }
    assert!(seen(world.evolution.session()) == seen(twin.evolution.session()));
}
/// Another process corrects the past, saves and compacts. The graphs that it replaced
/// are gone from the file, and one that still has their pins is told so. It is not told
/// of a conflict between two of them.
#[test]
fn graphs_that_somebody_else_compacted_away_are_in_no_conflict() {
    let mut world = World::new(3, true);
    for tick in 0..10 {
        let given = [(PROMPT, f64::from(tick) + 0.5), (WAITS, 0.25)];
        world.evolution.observe(&mut world.store, given).unwrap();
    }
    world.save().unwrap();
    // It reads them from the file from now on.
    world.store.hold_at_most(0);
    let old: Vec<Pin> = (0..10)
        .map(|tick| world.evolution.session().revision_at(tick).unwrap())
        .collect();
    let whole = world.repo.load(Verify::Now).unwrap();
    let told = |merged: Result<Merged, Error>| {
        merged.map(|merged| match merged {
            Merged::Clean(commit) => format!("{:?}", commit.pin()),
            Merged::Conflicts(conflicts) => format!("{conflicts:?}"),
        })
    };
    let ask = |store: &Store<'_>| {
        let mut said = vec![];
        for (i, a) in old.iter().enumerate() {
            for b in &old[i + 1..] {
                said.push(told(merge(store, *a, *b, 100)));
                said.push(told(revert(store, *b, *a, 100)));
            }
        }
        said
    };
    let right = ask(&whole);
    assert!(right.iter().any(Result::is_ok));

    let file = world.scratch.0.join("graph");
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
    let opened = sessions.open_evolution(&repo, NAME, Pupil::new(3), &mut store, LIMITS);
    let mut other = opened.unwrap().unwrap();
    other.intervene(&mut store, 0, PROMPT, Some(9.0)).unwrap();
    sessions
        .save_evolution(&mut repo, NAME, &mut other)
        .unwrap();
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, &[], 1 << 20).unwrap();

    let mut gone = 0;
    for (found, right) in ask(&world.store).into_iter().zip(right) {
        match found {
            Err(Error::Missing | Error::Incomplete) => gone += usize::from(right.is_ok()),
            found => assert_eq!(found, right),
        }
    }
    assert!(gone > 0);
}
