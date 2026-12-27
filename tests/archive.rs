#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Saving a session step by step against saving it at once.
#[path = "random/congruential_one.rs"]
mod random;
mod saved;

use knotrail::{
    compute::{Evolution, Session, Written},
    ordered2::{Failure, Graph, Store},
    snapshot::{pin, Error, Pin},
};
use random::Random;
use rusqlite::types::Value;
use saved::*;
use std::{
    env,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

impl File {
    /// All that makes up the session, byte for byte.
    fn evidence(&self) -> [Vec<Vec<Value>>; 2] {
        [
            self.rows("SELECT * FROM compute_session WHERE name='main'"),
            self.rows("SELECT * FROM compute_tick WHERE name='main' ORDER BY tick"),
        ]
    }
}
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.draw() % below
    }
}

#[test]
fn saving_step_by_step_gives_the_same_file_as_saving_at_once() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut refused, mut interrupted) = (0, 0);
    for seed in 0..10 {
        let mut r = Random(seed);
        let file = File::new();
        let mut archive = file.open(ROOMY);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        for _ in 0..30 {
            for _ in 0..r.next(4) {
                let (node, value) = (1 + r.next(NODES), r.next(UNLUCKY + 1));
                let tick = r.next(s.ticks().max(1));
                let outcome = match r.next(8) {
                    0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                    1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                    2 if s.ticks() > 0 => {
                        s.release(&g, tick).unwrap();
                        s.settle(&g)
                    }
                    // Fails if nothing was observed there.
                    3 if s.ticks() > 0 => {
                        _ = s.withdraw(&g, tick, node);
                        continue;
                    }
                    _ => s.observe(&g, [(node, value)]),
                };
                refused += usize::from(outcome.is_err());
            }
            match r.next(8) {
                // Somebody else saves there.
                0 => {
                    let mut stranger = Session::new(Sums, &g, LIMITS).unwrap();
                    (0..3).for_each(|n| _ = stranger.observe(&g, [(1, n)]).unwrap());
                    archive.save(NAME, &stranger).unwrap();
                    interrupted += 1;
                }
                // Or the same session under another name.
                1 => archive.save(OTHER, &s).unwrap(),
                2 => {
                    archive.save(NAME, &s).unwrap();
                    archive = file.open(ROOMY);
                    s = resume(&archive, &store);
                    s.settle(&g).unwrap();
                    assert_eq!(s.spent().physical.operations, 0);
                    s.change_options(|o| o.evaluation = Default::default());
                }
                _ => {}
            }
            archive.save(NAME, &s).unwrap();
            let whole = File::new();
            whole.open(ROOMY).save(NAME, &s).unwrap();
            assert_eq!(file.evidence(), whole.evidence());
            let held = file.causes();
            let live = live(&s);
            assert!(live
                .iter()
                .all(|cause| held.iter().any(|row| row[0] == *cause)));
            let sum = file.rows("SELECT sum(length(value)) FROM compute_result");
            let bytes = Value::Integer(archive.held().unwrap() as i64);
            assert!(sum[0][0] == bytes || held.is_empty());
        }
    }
    assert!(refused > 8 && interrupted > 20, "{refused} {interrupted}");
}

#[test]
fn a_later_save_writes_only_what_is_new() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    (0..50).for_each(|n| _ = s.observe(&g, [(1, n % UNLUCKY)]).unwrap());
    archive.save(NAME, &s).unwrap();
    // Only writes move these.
    file.run("CREATE TABLE writes(what TEXT) STRICT");
    for (table, event) in [
        ("compute_tick", "INSERT"),
        ("compute_tick", "DELETE"),
        ("compute_result", "INSERT"),
        ("compute_result", "UPDATE"),
    ] {
        file.run(&format!(
            "CREATE TRIGGER {table}_{event} AFTER {event} ON {table}
             BEGIN INSERT INTO writes VALUES('{table} {event}'); END"
        ));
    }
    s.observe(&g, [(1, 5)]).unwrap();
    archive.save(NAME, &s).unwrap();
    let writes = file.rows("SELECT what,count(*) FROM writes GROUP BY what ORDER BY what");
    let text = |what: &str, count| vec![Value::Text(what.into()), Value::Integer(count)];
    let expected = [
        text("compute_result INSERT", NODES as i64),
        text("compute_tick INSERT", 1),
    ];
    assert_eq!(writes, expected);
}

/// A database that notes the size of whatever is written to it.
fn watched(file: &File) {
    file.run("CREATE TABLE sizes(what TEXT, bytes INTEGER) STRICT");
    for (table, column) in [
        ("compute_tick", "observations"),
        ("compute_result", "value"),
        ("compute_session", "evidence"),
    ] {
        for event in ["INSERT", &format!("UPDATE OF {column}")] {
            let name = event.split(' ').next().unwrap();
            file.run(&format!(
                "CREATE TRIGGER size_{table}_{name} AFTER {event} ON {table}
                 BEGIN INSERT INTO sizes VALUES('{table}',length(NEW.{column})); END"
            ));
        }
    }
}
fn sizes(file: &File) -> (u64, u64, u64) {
    let rows = file.rows(
        "SELECT ifnull(sum(what='compute_tick'),0),ifnull(sum(what='compute_result'),0),
         ifnull(sum(bytes),0) FROM sizes",
    );
    let number = |v: &Value| match v {
        Value::Integer(n) => *n as u64,
        other => panic!("{other:?}"),
    };
    let found = (
        number(&rows[0][0]),
        number(&rows[0][1]),
        number(&rows[0][2]),
    );
    file.run("DELETE FROM sizes");
    found
}
#[test]
fn a_save_counts_what_it_writes_and_is_refused_before_it_writes_too_much() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let counted = |w: Written| (w.ticks, w.results, w.bytes);
    let early = |s: &mut Session<Sums>| _ = s.observe(&g, [(1, 1)]).unwrap();
    let late = |s: &mut Session<Sums>| {
        (2..7).for_each(|n| _ = s.observe(&g, [(1, n), (3, n)]).unwrap());
        s.intervene(&g, 1, 2, Some(9)).unwrap();
    };
    let start = |most| {
        let file = File::new();
        let archive = file.open_plain(ROOMY).with_most_written(most);
        watched(&file);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        early(&mut s);
        (file, archive, s)
    };
    let (file, archive, mut s) = start(u64::MAX);
    assert_eq!(archive.written(), Written::default());
    archive.save(NAME, &s).unwrap();
    let first = archive.written();
    assert_eq!(counted(first), sizes(&file));
    late(&mut s);
    archive.save(NAME, &s).unwrap();
    let second = archive.written();
    assert_eq!(counted(second), sizes(&file));
    assert_eq!(second.ticks, 5);
    assert!(second.bytes > first.bytes);
    let expected = (file.evidence(), file.causes());

    // All of them passed once. Each needs its own file, which is slow.
    let near = [first.bytes, second.bytes].map(|bytes| bytes - 1..=bytes);
    let limits = near.into_iter().flatten();
    for most in limits.chain((0..second.bytes).step_by(37)) {
        let (file, archive, mut s) = start(most);
        let is_limit = |r: Result<(), Failure>| matches!(r, Err(Failure::Graph(Error::Limit)));
        if most < first.bytes {
            assert!(is_limit(archive.save(NAME, &s)));
            assert_eq!(
                (sizes(&file), archive.written()),
                ((0, 0, 0), Written::default())
            );
            continue;
        }
        archive.save(NAME, &s).unwrap();
        let before = (file.evidence(), file.causes());
        late(&mut s);
        if most < second.bytes {
            // As often as one likes. Nothing is lost and nothing half written.
            for _ in 0..2 {
                assert!(is_limit(archive.save(NAME, &s)));
                assert_eq!((file.evidence(), file.causes()), before);
                assert_eq!(archive.written(), first);
            }
            continue;
        }
        archive.save(NAME, &s).unwrap();
        assert_eq!((file.evidence(), file.causes()), expected);
    }
}

#[test]
fn what_is_still_held_outlives_what_is_not() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    // Two ticks of results, at eight bytes each.
    let room = 2 * NODES * 8;
    let file = File::new();
    let archive = file.open(room);
    (0..2).for_each(|n| _ = s.observe(&g, [(1, n)]).unwrap());
    archive.save(NAME, &s).unwrap();
    for n in 0..5 {
        // Replaces every result of the last tick, and none of the first.
        s.intervene(&g, 1, 1, Some(100 + n)).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(archive.held().unwrap(), room);
    }
    let mut resumed = resume(&archive, &store);
    resumed.settle(&g).unwrap();
    assert_eq!(resumed.spent().physical.operations, 0);
}

#[test]
fn a_changed_or_missing_tick_is_refused() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    (0..4).for_each(|n| _ = s.observe(&g, [(1, n)]).unwrap());
    for damage in [
        "DELETE FROM compute_tick WHERE tick=3",
        "DELETE FROM compute_tick WHERE tick=0",
        "UPDATE compute_tick SET tick=9 WHERE tick=3",
        "UPDATE compute_tick SET tick=9 WHERE tick=1",
        "UPDATE compute_tick SET observations=(SELECT observations FROM compute_tick WHERE tick=1) WHERE tick=2",
        "INSERT INTO compute_tick SELECT name,4,observations FROM compute_tick WHERE tick=0",
        "UPDATE compute_session SET name='other'",
    ] {
        let file = File::new();
        file.open(ROOMY).save(NAME, &s).unwrap();
        assert!(file.run(damage) > 0);
        let name = if damage.contains(OTHER) { OTHER } else { NAME };
        let resumed = file.open(ROOMY).resume(name, Sums, &store, LIMITS);
        assert!(resumed.is_err(), "{damage}");
    }
}

/// As version 0.4 wrote it.
fn old(name: &str, domain: &str, body: &[u8]) -> Pin {
    let mut bytes = domain.as_bytes().to_vec();
    for field in [name.as_bytes(), body] {
        bytes.extend((field.len() as u64).to_le_bytes());
        bytes.extend(field);
    }
    pin(&bytes)
}
#[test]
fn a_session_saved_by_an_older_version_continues() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    (0..3).for_each(|n| _ = s.observe(&g, [(1, n), (2, 7)]).unwrap());
    s.intervene(&g, 1, 3, Some(40)).unwrap();
    for withdrawn in [false, true] {
        if withdrawn {
            s.withdraw(&g, 2, 2).unwrap();
        }
        let mut body = tip.to_vec();
        let mut number = |n: u64| body.extend(n.to_le_bytes());
        number(3);
        for n in 0..3 {
            [2, 1, 8, n, 2, 8, 7].into_iter().for_each(&mut number);
        }
        [1, 1, 3, 8, 40].into_iter().for_each(&mut number);
        let domain = match withdrawn {
            true => {
                [1, 2, 2].into_iter().for_each(&mut number);
                "knotrail.compute.evidence.2"
            }
            false => "knotrail.compute.evidence.1",
        };
        let file = File::new();
        let archive = file.open(ROOMY);
        let row = (NAME, old(NAME, domain, &body), &body);
        let insert = "INSERT INTO compute_session VALUES(?1,?2,?3)";
        file.db().execute(insert, row).unwrap();

        let mut resumed = resume(&archive, &store);
        resumed.settle(&g).unwrap();
        for (tick, node) in (0..3).flat_map(|t| (1..=NODES).map(move |n| (t, n))) {
            assert_eq!(resumed.cause(tick, node), s.cause(tick, node));
        }
        // The next save moves it to the new layout.
        archive.save(NAME, &resumed).unwrap();
        assert_eq!(file.evidence()[1].len(), 3);
        assert_eq!(resume(&archive, &store).ticks(), 3);
    }
}

/// Tells a copy of this test where to save until it is killed.
const CHILD: &str = "KNOTRAIL_TEST_ARCHIVE_DIR";
const SAVED: &str = "saved ";
/// Continues with tick after tick, saying so after each save.
fn save_forever(file: &File, store: &Store<'_>, g: &Graph<'_>) -> ! {
    let archive = file.open(ROOMY);
    let mut s = resume(&archive, store);
    s.settle(g).unwrap();
    s.change_options(|o| o.evaluation = Default::default());
    loop {
        s.observe(g, [(1, s.ticks() % UNLUCKY)]).unwrap();
        archive.save(NAME, &s).unwrap();
        println!("{SAVED}{}", s.ticks());
    }
}
/// Stops a process, not the power.
#[test]
fn a_killed_process_loses_no_saved_tick() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    if let Some(dir) = env::var_os(CHILD) {
        save_forever(&File(dir.into()), &store, &g);
    }
    let file = File::new();
    let first = Session::new(Sums, &g, LIMITS).unwrap();
    file.open(ROOMY).save(NAME, &first).unwrap();
    let mut saved = 0;
    for round in 0..20 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "a_killed_process_loses_no_saved_tick"])
            .arg("--nocapture")
            .env(CHILD, &file.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let ticks = lines.map_while(Result::ok);
        let mut ticks = ticks.filter_map(|l| l.split_once(SAVED)?.1.parse().ok());
        // However slow the machine is, some saves come first. Then stop it at
        // a moment that has nothing to do with them.
        saved = ticks.nth(round as usize % 3).unwrap();
        thread::sleep(Duration::from_millis(round * 7 % 45));
        child.kill().unwrap();
        saved = ticks.last().unwrap_or(saved);
        child.wait().unwrap();

        let mut resumed = resume(&file.open(ROOMY), &store);
        // The last save can finish just before it is reported.
        assert!((saved..=saved + 1).contains(&resumed.ticks()));
        resumed.settle(&g).unwrap();
        assert_eq!(resumed.spent().physical.operations, 0);
        let mut cold = Session::new(Sums, &g, LIMITS).unwrap();
        for tick in 0..resumed.ticks() {
            cold.observe(&g, [(1, tick % UNLUCKY)]).unwrap();
        }
        assert_eq!(live(&resumed), live(&cold));
        saved = resumed.ticks();
    }
    assert!(saved > 20, "{saved}");
}

#[test]
fn a_failed_save_does_not_forget_known_damage() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save(NAME, &observed(&g, [1, 2])).unwrap();
    file.run("UPDATE compute_result SET value=zeroblob(8) WHERE sequence=1");
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    file.run(
        "CREATE TRIGGER full BEFORE INSERT ON compute_result BEGIN SELECT RAISE(ABORT,'full'); END",
    );
    assert!(archive.save(NAME, &s).is_err());
    file.run("DROP TRIGGER full");
    archive.save(NAME, &s).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
#[test]
fn a_session_in_memory_repairs_lost_and_added_ticks() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    for damage in [
        "DELETE FROM compute_tick WHERE tick=1",
        "UPDATE compute_tick SET tick=9 WHERE tick=2",
        "INSERT INTO compute_tick SELECT name,3,observations FROM compute_tick WHERE tick=0",
    ] {
        let file = File::new();
        let archive = file.open(ROOMY);
        let mut s = observed(&g, [1, 2, 3]);
        archive.save(NAME, &s).unwrap();
        file.run(damage);
        s.observe(&g, [(1, 5)]).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(live(&s).len(), 4 * NODES as usize);
        assert_eq!(reruns(&file, &store, &g, ROOMY), 0, "{damage}");
    }
}
/// The same after a restart, when the damage comes before the first save, and
/// when the archive itself saved something else since.
#[test]
fn damage_is_noticed_whatever_was_saved_or_read_before() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    for is_resumed in [false, true] {
        for saves_between in 0..3 {
            let file = File::new();
            let archive = file.open(ROOMY);
            let mut s = observed(&g, [1, 2, 3]);
            archive.save(NAME, &s).unwrap();
            if is_resumed {
                s = resume(&archive, &store);
                s.settle(&g).unwrap();
                s.change_options(|o| o.evaluation = Default::default());
            }
            let mut other = observed(&g, [7]);
            let mut save_other = || {
                other.observe(&g, [(2, 8)]).unwrap();
                archive.save(OTHER, &other).unwrap();
            };
            (0..saves_between).for_each(|_| save_other());
            file.run("DELETE FROM compute_tick WHERE tick=1 AND name='main'");
            (0..saves_between).for_each(|_| save_other());
            s.observe(&g, [(1, 5)]).unwrap();
            archive.save(NAME, &s).unwrap();
            assert_eq!(archive.written().ticks, 4);
            assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
            // Nobody else wrote since, so the next one adds a tick and no more.
            s.observe(&g, [(1, 6)]).unwrap();
            archive.save(NAME, &s).unwrap();
            assert_eq!(archive.written().ticks, 1);
        }
    }
}
#[test]
fn an_evolution_is_not_saved_as_a_session() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let mut e = Evolution::new(Sums, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    e.observe(&mut store, [(1, 4)]).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    assert!(archive.save(NAME, e.session()).is_err());
    archive.save_evolution(NAME, &e).unwrap();
}
/// Run something that breaks on purpose.
fn broken(run: impl FnOnce()) {
    let run = std::panic::AssertUnwindSafe(run);
    assert!(std::panic::catch_unwind(run).is_err());
}
#[test]
fn a_panic_leaves_a_session_and_an_evolution_as_they_were() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let mut e = Evolution::new(Sums, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    (0..3).for_each(|v| _ = e.observe(&mut store, [(1, v)]).unwrap());
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save_evolution(NAME, &e).unwrap();
    let before = (file.evidence(), live(e.session()));
    broken(|| _ = e.observe(&mut store, [(2, BROKEN)]));
    e.settle(&store).unwrap();
    archive.save_evolution(NAME, &e).unwrap();
    assert!((file.evidence(), live(e.session())) == before);

    let g = Graph::open(&store, tip).unwrap();
    let mut s = observed(&g, [1, 2]);
    let before = live(&s);
    broken(|| _ = s.observe(&g, [(2, BROKEN)]));
    assert_eq!((s.ticks(), live(&s)), (2, before));
    s.observe(&g, [(2, 5)]).unwrap();
    let mut cold = observed(&g, [1, 2]);
    cold.observe(&g, [(2, 5)]).unwrap();
    assert_eq!(live(&s), live(&cold));
}
