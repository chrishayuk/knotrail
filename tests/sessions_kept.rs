#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What saving again and again leaves behind: after refusals, damage and failures, for
//! sessions that share their results, and when there is not room for everything.
#[path = "saved/desk.rs"]
mod desk;
#[path = "random/congruential_one.rs"]
mod random;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use desk::{Desk, NAME, OTHER, ROOMY};
use knotrail::{
    compute::{tables::Failed, Evaluation, Evolution, Options, Session, Sessions, Unopened},
    ordered2::{Durability, Failure, Graph, Repository},
    Error,
};
use random::Random;
use saved::{live, observed, Bytes, Sums, BROKEN, LIMITS, NODES, UNLUCKY};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
    thread,
};

const ON_DEMAND: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..LIMITS
};
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.draw() % below
    }
}
impl Desk {
    fn save(&mut self, sessions: &Sessions<Bytes>, name: &str, s: &mut Session<Sums>) {
        sessions.save(&mut self.repo, name, s).unwrap();
        self.audit_of(name).unwrap();
    }
    fn open_as(&self, sessions: &Arc<Sessions<Bytes>>, name: &str) -> Session<Sums> {
        let opened = sessions.open(&self.repo, name, Sums, &self.store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// How much runs again after reading the file anew. The results have to be those.
    fn reruns(&mut self, name: &str, room: u64, s: &Session<Sums>) -> u64 {
        let sessions = self.sessions(room);
        let mut again = self.open_as(&sessions, name);
        again.settle(&self.graph()).unwrap();
        assert_eq!(live(&again), live(s));
        for (tick, id) in (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id))) {
            assert_eq!(again.value(tick, id), s.value(tick, id));
            assert_eq!(again.provenance(tick, id), s.provenance(tick, id));
        }
        again.spent().physical.operations
    }
}
/// Refused calls, strangers under the same name, others under their own and restarts
/// in between.
#[test]
fn saving_step_by_step_keeps_what_the_session_is() {
    let (mut refused, mut strangers, mut opened) = (0, 0, 0);
    for seed in 0..10 {
        let mut r = Random(seed);
        let mut desk = Desk::new();
        let mut sessions = desk.sessions(ROOMY);
        let mut s = Session::new(Sums, &desk.graph(), LIMITS).unwrap();
        for _ in 0..30 {
            for _ in 0..r.next(4) {
                let (node, value) = (1 + r.next(NODES), r.next(UNLUCKY + 1));
                let tick = r.next(s.ticks().max(1));
                let g = desk.graph();
                let outcome = match r.next(8) {
                    0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                    1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                    2 if s.ticks() > 0 => {
                        s.release(&g, tick).unwrap();
                        s.settle(&g)
                    }
                    // Refused if nothing was observed there.
                    3 if s.ticks() > 0 => s.withdraw(&g, tick, node),
                    _ => s.observe(&g, [(node, value)]),
                };
                refused += usize::from(outcome.is_err());
            }
            desk.save(&sessions, NAME, &mut s);
            match r.next(6) {
                0 => {
                    let mut stranger = observed(&desk.graph(), 0..3);
                    let taken = sessions.save(&mut desk.repo, NAME, &mut stranger);
                    let stale = matches!(taken, Err(Failed::Store(Failure::Graph(Error::Stale))));
                    assert!(stale);
                    desk.save(&sessions, &format!("other {strangers}"), &mut stranger);
                    strangers += 1;
                }
                1 => {
                    sessions = desk.sessions(ROOMY);
                    s = desk.open(&sessions, LIMITS);
                    opened += 1;
                }
                _ => {}
            }
            assert_eq!(desk.reruns(NAME, ROOMY, &s), 0, "seed {seed}");
        }
    }
    let met = [refused > 8, strangers > 20, opened > 20];
    assert_eq!(met, [true; 3], "{refused} {strangers} {opened}");
}
#[test]
fn a_save_that_would_write_too_much_changes_nothing_and_can_be_repeated() {
    let late = |desk: &Desk, s: &mut Session<Sums>| {
        let g = desk.graph();
        (2..7).for_each(|n| _ = s.observe(&g, [(1, n), (3, n)]).unwrap());
        s.intervene(&g, 1, 2, Some(9)).unwrap();
    };
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1]);
    desk.save(&sessions, NAME, &mut s);
    let first = sessions.written().bytes;
    late(&desk, &mut s);
    desk.save(&sessions, NAME, &mut s);
    let second = sessions.written().bytes;
    assert!(second > first);
    let near = [first, second].map(|bytes| bytes - 1..=bytes);
    for most in near.into_iter().flatten().chain((0..second).step_by(337)) {
        let mut desk = Desk::new();
        let limited = Sessions::of(&mut desk.repo, Bytes, ROOMY).unwrap();
        let limited = limited.with_most_written(most);
        let mut s = observed(&desk.graph(), [1]);
        for (needed, is_second) in [(first, false), (second, true)] {
            if is_second {
                late(&desk, &mut s);
            }
            let before = limited.look(&desk.repo, NAME).unwrap();
            for _ in 0..2 {
                let saved = limited.save(&mut desk.repo, NAME, &mut s);
                if most >= needed {
                    saved.unwrap();
                    continue;
                }
                let is_limit = matches!(saved, Err(Failed::Store(Failure::Graph(Error::Limit))));
                assert!(is_limit, "{most} of {needed}");
                assert_eq!(limited.look(&desk.repo, NAME).unwrap(), before);
            }
            if most < needed {
                break;
            }
            desk.audit().unwrap();
            assert_eq!(desk.reruns(NAME, ROOMY, &s), 0);
        }
        // What was refused is saved by whoever may write it.
        let sessions = desk.sessions(ROOMY);
        desk.save(&sessions, NAME, &mut s);
        assert_eq!(desk.reruns(NAME, ROOMY, &s), 0);
    }
}
/// Let the database note the size of whatever is written to it.
fn watch(desk: &Desk) {
    let db = desk.db();
    db.execute_batch("CREATE TABLE sizes(what TEXT, bytes INTEGER) STRICT")
        .unwrap();
    let row = "iif(NEW.provenance IS NULL,72,104)";
    for (table, event, bytes) in [
        ("knotrail_log", "INSERT", "length(NEW.entry)"),
        ("knotrail_session", "UPDATE", "length(NEW.content)"),
        ("knotrail_placed", "INSERT", row),
        ("knotrail_placed", "UPDATE", row),
        ("knotrail_result", "INSERT", "121+length(NEW.value)"),
        (
            "knotrail_result",
            "UPDATE OF value",
            "121+length(NEW.value)",
        ),
    ] {
        let name = event.split(' ').next().unwrap();
        let noted = format!(
            "CREATE TRIGGER size_{table}_{name} AFTER {event} ON {table}
             BEGIN INSERT INTO sizes VALUES('{table} {name}',{bytes}); END"
        );
        db.execute_batch(&noted).unwrap();
    }
}
#[test]
fn a_save_counts_what_the_database_got() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    watch(&desk);
    let mut s = observed(&desk.graph(), [1]);
    for round in 0..4 {
        match round {
            0 => {}
            1 => (2..7).for_each(|n| _ = s.observe(&desk.graph(), [(1, n), (3, n)]).unwrap()),
            2 => _ = s.intervene(&desk.graph(), 1, 2, Some(9)).unwrap(),
            _ => assert!(desk.run("UPDATE knotrail_result SET value=zeroblob(8)") > 0),
        }
        if round == 3 {
            s = desk.open(&sessions, LIMITS);
            s.settle(&desk.graph()).unwrap();
        }
        desk.run("DELETE FROM sizes");
        desk.save(&sessions, NAME, &mut s);
        let added = |table| {
            let what = format!("SELECT count(*) FROM sizes WHERE what='{table} INSERT'");
            desk.count(&what) as u64
        };
        let written = sessions.written();
        assert_eq!(
            [written.entries, written.rows, written.results],
            ["knotrail_log", "knotrail_placed", "knotrail_result"].map(added),
        );
        let bytes = desk.count("SELECT sum(bytes) FROM sizes") as u64;
        assert_eq!(written.bytes, bytes, "round {round}");
    }
}
/// It has the log of the first name, and there are no copies of a session.
#[test]
fn a_saved_session_is_not_saved_under_another_name() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let is_stale = |saved| matches!(saved, Err(Failed::Store(Failure::Graph(Error::Stale))));
    let mut s = observed(&desk.graph(), [1, 2]);
    desk.save(&sessions, NAME, &mut s);
    let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
    e.observe(&mut desk.store, [(1, 1)]).unwrap();
    let saved = sessions.save_evolution(&mut desk.repo, "learned", &mut e);
    saved.unwrap();
    for is_opened in [false, true] {
        if is_opened {
            s = desk.open(&sessions, LIMITS);
        }
        assert!(is_stale(sessions.save(&mut desk.repo, OTHER, &mut s)));
        assert!(is_stale(sessions.save_evolution(
            &mut desk.repo,
            OTHER,
            &mut e
        )));
        assert!(sessions.look(&desk.repo, OTHER).unwrap().is_none());
        // It goes on under its own.
        s.observe(&desk.graph(), [(1, 3)]).unwrap();
        desk.save(&sessions, NAME, &mut s);
        assert_eq!(desk.reruns(NAME, ROOMY, &s), 0);
    }
}
#[test]
fn a_changed_or_missing_entry_of_the_log_is_refused() {
    for damage in [
        "DELETE FROM knotrail_log WHERE number=3",
        "DELETE FROM knotrail_log WHERE number=0",
        "DELETE FROM knotrail_log WHERE number=(SELECT max(number) FROM knotrail_log)",
        "UPDATE knotrail_log SET number=99 WHERE number=2",
        "UPDATE knotrail_log SET entry=(SELECT entry FROM knotrail_log WHERE number=1) WHERE number=2",
        "UPDATE knotrail_session SET name='other'",
        "UPDATE knotrail_session SET digest=zeroblob(32)",
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), 0..4);
        desk.save(&sessions, NAME, &mut s);
        assert!(desk.run(damage) > 0, "{damage}");
        let name = if damage.contains(OTHER) { OTHER } else { NAME };
        let opened = sessions.open(&desk.repo, name, Sums, &desk.store, LIMITS);
        assert!(matches!(opened, Err(Unopened::Saved(_))), "{damage}");
    }
}
/// The values of a tick are in the log, so its row is made again.
#[test]
fn a_session_in_memory_repairs_lost_and_changed_ticks() {
    for damage in [
        "DELETE FROM knotrail_tick WHERE tick=1",
        "UPDATE knotrail_tick SET tick=9 WHERE tick=2",
        "UPDATE knotrail_tick SET content=(SELECT content FROM knotrail_tick WHERE tick=0) WHERE tick=1",
        "INSERT INTO knotrail_tick SELECT session,3,digest,content FROM knotrail_tick WHERE tick=0",
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), 0..3);
        desk.save(&sessions, NAME, &mut s);
        assert!(desk.run(damage) > 0, "{damage}");
        s.observe(&desk.graph(), [(1, 5)]).unwrap();
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        // Whatever the save left, opening and saving once makes it whole.
        assert_eq!(desk.reruns(NAME, ROOMY, &s), 0, "{damage}");
        let mut s = desk.open(&sessions, LIMITS);
        s.observe(&desk.graph(), [(1, 6)]).unwrap();
        desk.save(&sessions, NAME, &mut s);
        assert_eq!(desk.reruns(NAME, ROOMY, &s), 0, "{damage}");
    }
}
/// By another connection, before and after the same Sessions saved something else.
#[test]
fn a_lost_row_is_noticed_whatever_was_saved_or_read_before() {
    let lost = [
        "DELETE FROM knotrail_tick WHERE session=1 AND tick=1",
        "DELETE FROM knotrail_placed WHERE session=1 AND first=1",
        "DELETE FROM knotrail_result WHERE number=5",
    ];
    for (damage, is_opened, between) in lost
        .iter()
        .flat_map(|damage| [false, true].map(|is_opened| (damage, is_opened)))
        .flat_map(|(damage, is_opened)| (0..3).map(move |n| (damage, is_opened, n)))
    {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2, 3]);
        desk.save(&sessions, NAME, &mut s);
        if is_opened {
            s = desk.open(&sessions, LIMITS);
            s.settle(&desk.graph()).unwrap();
        }
        let mut other = observed(&desk.graph(), [70]);
        let mut save_other = |desk: &mut Desk| {
            for _ in 0..between {
                other.observe(&desk.graph(), [(2, 80)]).unwrap();
                sessions.save(&mut desk.repo, OTHER, &mut other).unwrap();
            }
        };
        save_other(&mut desk);
        assert!(desk.run(damage) > 0, "{damage}");
        save_other(&mut desk);
        s.observe(&desk.graph(), [(1, 5)]).unwrap();
        // It may leave the repair to whoever opens the session next.
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        let context = format!("{damage}, {is_opened}, {between}");
        assert!(desk.reruns(NAME, ROOMY, &s) <= 1, "{context}");
        // The next one to open and save makes the rows whole. Only if a result is lost does
        // that drop all of them. Then it gives up what it took, and the save after that writes
        // them. The last save adds a tick and no more.
        let last = if damage.contains(" knotrail_result ") {
            8
        } else {
            7
        };
        let mut s = desk.open(&sessions, LIMITS);
        s.settle(&desk.graph()).unwrap();
        for value in 6..=last {
            s.observe(&desk.graph(), [(1, value)]).unwrap();
            desk.save(&sessions, NAME, &mut s);
        }
        assert_eq!(desk.reruns(NAME, ROOMY, &s), 0, "{context}");
        let written = sessions.written();
        let all = (written.entries, written.rows, written.results);
        assert_eq!(all, (1, NODES, NODES), "{context}");
    }
}
#[test]
fn a_failed_save_does_not_forget_known_damage() {
    const DAMAGE: &str = "UPDATE knotrail_result SET value=zeroblob(8) WHERE number=
        (SELECT min(number) FROM knotrail_result)";
    let mut failures = 0;
    for table in ["knotrail_result", "knotrail_placed", "knotrail_derived"] {
        for event in ["INSERT", "UPDATE", "DELETE"] {
            let mut desk = Desk::new();
            let sessions = desk.sessions(ROOMY);
            let mut s = observed(&desk.graph(), [1, 2]);
            desk.save(&sessions, NAME, &mut s);
            assert_eq!(desk.run(DAMAGE), 1);
            let mut s = desk.open(&sessions, LIMITS);
            s.settle(&desk.graph()).unwrap();
            assert!(sessions.rejected() > 0);
            let db = desk.db();
            let full = format!(
                "CREATE TRIGGER full BEFORE {event} ON {table}
                 BEGIN SELECT RAISE(ABORT,'full'); END"
            );
            db.execute_batch(&full).unwrap();
            failures += usize::from(sessions.save(&mut desk.repo, NAME, &mut s).is_err());
            db.execute_batch("DROP TRIGGER full").unwrap();
            desk.save(&sessions, NAME, &mut s);
            assert_eq!(desk.reruns(NAME, ROOMY, &s), 0, "{event} {table}");
        }
    }
    assert!(failures > 2, "{failures}");
}
/// Run something that breaks on purpose.
fn broken(run: impl FnOnce()) {
    assert!(catch_unwind(AssertUnwindSafe(run)).is_err());
}
#[test]
fn a_panic_leaves_what_is_saved_as_it_was() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    desk.save(&sessions, NAME, &mut s);
    let row = sessions.look(&desk.repo, NAME).unwrap();
    broken(|| _ = s.observe(&desk.graph(), [(2, BROKEN)]));
    desk.save(&sessions, NAME, &mut s);
    assert_eq!(sessions.look(&desk.repo, NAME).unwrap(), row);
    s.observe(&desk.graph(), [(2, 5)]).unwrap();
    desk.save(&sessions, NAME, &mut s);
    assert_eq!(desk.reruns(NAME, ROOMY, &s), 0);

    let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
    for value in 0..3 {
        e.observe(&mut desk.store, [(1, value)]).unwrap();
    }
    let saved = sessions.save_evolution(&mut desk.repo, OTHER, &mut e);
    saved.unwrap();
    let row = sessions.look(&desk.repo, OTHER).unwrap();
    broken(|| _ = e.observe(&mut desk.store, [(2, BROKEN)]));
    e.settle(&desk.store).unwrap();
    let saved = sessions.save_evolution(&mut desk.repo, OTHER, &mut e);
    saved.unwrap();
    assert_eq!(sessions.look(&desk.repo, OTHER).unwrap(), row);
    let store = &mut desk.store;
    let again = sessions.open_evolution(&desk.repo, OTHER, Sums, store, LIMITS);
    assert_eq!(live(again.unwrap().unwrap().session()), live(e.session()));
}
/// The bytes that so many ticks of one session need.
fn room_for(ticks: u64) -> u64 {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), 0..ticks);
    desk.save(&sessions, NAME, &mut s);
    sessions.held(&desk.repo).unwrap()
}
#[test]
fn what_no_longer_holds_goes_before_what_does() {
    let mut desk = Desk::new();
    let room = room_for(3) - 1;
    let sessions = desk.sessions(room);
    let mut other = observed(&desk.graph(), [7]);
    desk.save(&sessions, OTHER, &mut other);
    let mut s = observed(&desk.graph(), [1]);
    desk.save(&sessions, NAME, &mut s);
    for n in 0..5 {
        s.intervene(&desk.graph(), 0, 1, Some(100 + n)).unwrap();
        desk.save(&sessions, NAME, &mut s);
        assert!(sessions.held(&desk.repo).unwrap() <= room);
    }
    assert_eq!(desk.reruns(NAME, room, &s), 0);
    assert_eq!(desk.reruns(OTHER, room, &other), 0);
}
/// Somebody else needed the room. With more of it, everything comes back.
#[test]
fn a_save_brings_back_what_another_save_dropped() {
    let mut desk = Desk::new();
    let room = room_for(3) - 1;
    let sessions = desk.sessions(room);
    let mut ours = observed(&desk.graph(), [1, 2]);
    desk.save(&sessions, NAME, &mut ours);
    let mut other = observed(&desk.graph(), [7, 8]);
    desk.save(&sessions, OTHER, &mut other);
    ours.observe(&desk.graph(), [(1, 3)]).unwrap();
    desk.save(&sessions, NAME, &mut ours);
    let ran = desk.reruns(NAME, room, &ours) + desk.reruns(OTHER, room, &other);
    assert!(ran > 0);
    let sessions = desk.sessions(ROOMY);
    let mut ours = desk.open_as(&sessions, NAME);
    ours.settle(&desk.graph()).unwrap();
    desk.save(&sessions, NAME, &mut ours);
    assert_eq!(desk.reruns(NAME, ROOMY, &ours), 0);
}
/// Each tick takes the room of an old one, and the others are not written again.
#[test]
fn a_full_file_still_gets_only_what_is_new() {
    let full = room_for(12);
    let mut desk = Desk::new();
    let sessions = desk.sessions(full);
    let mut s = observed(&desk.graph(), 0..12);
    desk.save(&sessions, NAME, &mut s);
    for value in 100..106 {
        s.observe(&desk.graph(), [(1, value)]).unwrap();
        desk.save(&sessions, NAME, &mut s);
        let written = sessions.written();
        let all = (written.entries, written.rows, written.results);
        assert_eq!(all, (1, NODES, NODES));
        assert!(sessions.held(&desk.repo).unwrap() <= full);
    }
}
/// Every process asks for one result, adds a tick and saves. The file is full.
#[test]
fn what_every_restart_asks_for_is_not_the_first_to_go() {
    let full = room_for(12);
    let mut desk = Desk::new();
    let sessions = desk.sessions(full);
    let mut first = observed(&desk.graph(), 0..12);
    desk.save(&sessions, NAME, &mut first);
    let mut ran = vec![];
    for round in 0..6 {
        let sessions = desk.sessions(full);
        let mut s = desk.open(&sessions, ON_DEMAND);
        let g = desk.graph();
        s.demand(&g, s.ticks() - 1, [1]).unwrap();
        ran.push(s.spent().physical.operations);
        s.observe(&g, [(1, 100 + round)]).unwrap();
        s.demand(&g, s.ticks() - 1, [1]).unwrap();
        desk.save(&sessions, NAME, &mut s);
    }
    assert_eq!(ran, [0; 6], "operations that ran again after each restart");
}
/// They have the same causes, so one row serves all until one of them changes.
#[test]
fn sessions_that_share_results_never_lose_those_of_each_other() {
    let (mut whole, mut short) = (0, 0);
    for seed in 0..40 {
        let mut r = Random(seed);
        let room = [room_for(2) + 200, room_for(4), ROOMY][seed as usize % 3];
        let mut desk = Desk::new();
        let mut all = [NAME, OTHER, "third"].map(|name| (name, observed(&desk.graph(), [1, 2])));
        let mut sessions = desk.sessions(room);
        for _ in 0..25 {
            let (name, s) = &mut all[r.next(3) as usize];
            for _ in 0..r.next(3) {
                let (tick, node) = (r.next(s.ticks()), 1 + r.next(NODES));
                let value = [None, Some(1), Some(2)][r.next(3) as usize];
                s.intervene(&desk.graph(), tick, node, value).unwrap();
            }
            if r.next(4) == 0 {
                sessions = desk.sessions(room);
            }
            desk.save(&sessions, name, s);
            if r.next(4) == 0 {
                *s = desk.open_as(&sessions, name);
                s.settle(&desk.graph()).unwrap();
            }
            assert!(sessions.held(&desk.repo).unwrap() <= room);
            match desk.reruns(name, room, s) {
                0 => whole += 1,
                ran => {
                    assert_ne!(room, ROOMY, "seed {seed}: {ran} ran");
                    short += 1;
                }
            }
        }
        // Nobody was harmed by what the others wrote since.
        for (name, s) in &mut all {
            desk.save(&sessions, name, s);
        }
        for (name, s) in &all {
            let ran = desk.reruns(name, room, s);
            assert!(ran == 0 || room != ROOMY, "seed {seed}: {ran} ran");
        }
    }
    assert!(whole > 300 && short > 20, "{whole} {short}");
}
#[test]
fn a_session_belongs_to_the_repository_that_it_was_saved_in() {
    let (mut one, mut two) = (Desk::new(), Desk::new());
    let (from, to) = (one.sessions(ROOMY), two.sessions(ROOMY));
    let mut s = observed(&one.graph(), [1, 2]);
    one.save(&from, NAME, &mut s);
    assert!(to.save(&mut two.repo, NAME, &mut s).is_err());
    assert!(to.look(&two.repo, NAME).unwrap().is_none());
    // It goes on where it was.
    s.observe(&one.graph(), [(1, 3)]).unwrap();
    one.save(&from, NAME, &mut s);
    assert_eq!(one.reruns(NAME, ROOMY, &s), 0);
}
/// The tables are made by whoever comes first.
#[test]
fn many_can_begin_to_save_in_one_repository() {
    for _ in 0..20 {
        let desk = Desk::new();
        let (file, tip, store) = (desk.scratch.0.join("graph"), desk.tip, &desk.store);
        thread::scope(|scope| {
            for n in 0..6 {
                let file = &file;
                scope.spawn(move || {
                    let mut repo = Repository::open(file, Durability::System).unwrap();
                    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
                    let mut s = observed(&Graph::open(store, tip).unwrap(), [n]);
                    let name = format!("session {n}");
                    sessions.save(&mut repo, &name, &mut s).unwrap();
                });
            }
        });
        (0..6).for_each(|n| desk.audit_of(&format!("session {n}")).unwrap());
    }
}
