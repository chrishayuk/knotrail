//! A save changes the list of sessions and the counts of results by its own rows alone.
//! What is wrong with another row stays wrong, whatever is saved.
use super::{
    meanwhile::{Bytes, Given},
    Sessions,
};
use crate::{
    compute::{
        log::tables::{guarded, held, Failed, Ledger, Start},
        tables, Call, Evolution, Evolve, Operations, Options, Session,
    },
    ordered2::{
        commit, pages::Table, Body, Damage, Durability, Edit, Failure, Graph, Note, Occurrence,
        Repository, Store, Verify,
    },
    pin, Error, Pin,
};
use rusqlite::{params_from_iter, types::Value};
use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

const ROOMY: u64 = 1 << 20;
const SAVES: u64 = 8;

struct Desk {
    dir: PathBuf,
    store: Store<'static>,
    tip: Pin,
    repo: Repository,
    sessions: Arc<Sessions<Bytes>>,
}
impl Drop for Desk {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.dir);
    }
}
impl Desk {
    fn new(capacity: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-alone-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        let mut repo = Repository::create(&dir.join("graph"), Durability::System).unwrap();
        let mut store = Store::new();
        let node = Edit::PutNode(1, Body::new("Given", 1, &[]).unwrap());
        let first = commit(&store, &[], &[node]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let tip = first.admit(&mut store).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bytes, capacity).unwrap());
        Self {
            dir,
            store,
            tip,
            repo,
            sessions,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    fn begin(&self) -> Session<Given> {
        Session::new(Given, &self.graph(), Options::DEFAULT).unwrap()
    }
    fn tell(&self, session: &mut Session<Given>, value: u64) {
        session.observe(&self.graph(), [(1, value)]).unwrap();
    }
    fn save(&mut self, name: &str, session: &mut Session<Given>) -> Result<(), Failed> {
        self.sessions.save(&mut self.repo, name, session)
    }
    fn many(&mut self, name: &str, session: &mut Session<Given>, first: u64) {
        for value in first..first + SAVES {
            self.tell(session, value);
            self.save(name, session).unwrap();
        }
    }
    /// So that other rows of the list stand on other pages than the next one.
    fn crowd(&mut self) {
        for n in 0..40 {
            let mut one = self.begin();
            self.tell(&mut one, n);
            self.save(&format!("one of many {n}"), &mut one).unwrap();
        }
    }
    /// Until saves of this session write only pages that were seen before. A save that writes
    /// another one reads everything, and refuses whatever is wrong anywhere.
    fn learn_pages(&mut self, mine: &mut Session<Given>) {
        for _ in 0..6 {
            self.many("mine", mine, 100);
        }
        assert!(self.repo.has_map());
    }
    /// Take the row out, and return what puts it back.
    fn take(&mut self, table: &str, which: &str) -> (String, Vec<Value>) {
        let row = self.repo.read(|tx| {
            let mut find = tx.prepare(&format!("SELECT * FROM {table} WHERE {which}"))?;
            let columns = find.column_count();
            let all = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
            find.query_row([], all).map_err(Failure::from)
        });
        let row: Vec<Value> = row.unwrap();
        let delete = format!("DELETE FROM {table} WHERE {which}");
        self.repo.hurt_unseen(&delete, []);
        let places = vec!["?"; row.len()].join(",");
        (format!("INSERT INTO {table} VALUES({places})"), row)
    }
    fn give(&mut self, (sql, row): &(String, Vec<Value>)) {
        self.repo.hurt_unseen(sql, params_from_iter(row));
    }
    /// Whoever reads the whole list.
    fn is_listed(&self) -> bool {
        match self.sessions.look(&self.repo, "mine") {
            Ok(found) => {
                assert!(found.is_some());
                true
            }
            Err(Failed::Store(Failure::Damaged(Damage::Sessions))) => false,
            Err(other) => panic!("{other:?}"),
        }
    }
    fn audit(&self, name: &str) -> Result<(), Failed> {
        let lineage = self.repo.lineage();
        self.repo
            .read(|tx| tables::audit(tx, &lineage, name).map(drop))
    }
}
#[test]
fn a_lost_row_of_another_session_stays_lost_whatever_is_saved() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.crowd();
    desk.many("mine", &mut mine, 100);
    desk.learn_pages(&mut mine);
    assert!(desk.is_listed());
    let lost = desk.take("knotrail_session", "name='theirs'");
    assert!(!desk.is_listed());
    desk.many("mine", &mut mine, 200);
    assert!(!desk.is_listed());
    // Neither of these can be answered from one row.
    for name in ["theirs", "new"] {
        let refused = desk.save(name, &mut desk.begin());
        let is = matches!(
            refused,
            Err(Failed::Store(Failure::Damaged(Damage::Sessions)))
        );
        assert!(is, "{refused:?}");
    }
    desk.many("mine", &mut mine, 300);
    assert!(!desk.is_listed());
    // Only the row itself makes the list right again, so nothing else was changed.
    desk.give(&lost);
    assert!(desk.is_listed());
    desk.many("theirs", &mut theirs, 400);
    desk.audit("mine").unwrap();
    desk.audit("theirs").unwrap();
}
#[test]
fn an_older_row_of_another_session_stays_wrong_and_one_of_its_own_is_refused() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    let older = desk.take("knotrail_session", "name='theirs'");
    desk.give(&older);
    desk.many("theirs", &mut theirs, 50);
    desk.crowd();
    desk.many("mine", &mut mine, 100);
    desk.learn_pages(&mut mine);
    let newer = desk.take("knotrail_session", "name='theirs'");
    desk.give(&older);
    desk.many("mine", &mut mine, 200);
    assert!(!desk.is_listed());
    desk.tell(&mut theirs, 1);
    let refused = desk.save("theirs", &mut theirs);
    let is = matches!(
        refused,
        Err(Failed::Store(Failure::Damaged(Damage::Sessions)))
    );
    assert!(is, "{refused:?}");
    desk.take("knotrail_session", "name='theirs'");
    desk.give(&newer);
    assert!(desk.is_listed());
    desk.save("theirs", &mut theirs).unwrap();
}
/// On the page that a save writes, a lost row of another session is noticed at once.
#[test]
fn a_lost_row_beside_the_own_one_is_refused() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.many("mine", &mut mine, 100);
    let lost = desk.take("knotrail_session", "name='theirs'");
    desk.tell(&mut mine, 1);
    let refused = desk.save("mine", &mut mine);
    let is = matches!(
        refused,
        Err(Failed::Store(Failure::Damaged(Damage::Sessions)))
    );
    assert!(is, "{refused:?}");
    desk.give(&lost);
    desk.many("mine", &mut mine, 200);
    desk.audit("theirs").unwrap();
}
#[test]
fn a_lost_result_stays_missing_in_the_count_whatever_is_saved() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.many("mine", &mut mine, 100);
    desk.audit("theirs").unwrap();
    let lost = desk.take("knotrail_result", "number=2");
    assert!(desk.audit("theirs").is_err());
    desk.many("mine", &mut mine, 200);
    assert!(desk.audit("theirs").is_err());
    desk.give(&lost);
    desk.audit("theirs").unwrap();
    desk.audit("mine").unwrap();
}
#[test]
fn a_lost_count_of_another_session_is_met_by_its_own_save() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.many("mine", &mut mine, 100);
    desk.take("knotrail_derived", "session=1");
    desk.many("mine", &mut mine, 200);
    assert!(desk.audit("theirs").is_err());
    desk.many("theirs", &mut theirs, 300);
    desk.audit("theirs").unwrap();
    desk.audit("mine").unwrap();
}
/// Then nothing that was seen before counts.
#[test]
fn what_another_connection_wrote_is_read_again() {
    let mut desk = Desk::new(1_500);
    let file = desk.dir.join("graph");
    let mut other = Repository::open(&file, Durability::System).unwrap();
    // It fills the room, and the next save here has to notice that.
    let there = Arc::new(Sessions::of(&mut other, Bytes, ROOMY).unwrap());
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    there.save(&mut other, "theirs", &mut theirs).unwrap();
    // Otherwise the page that both rows stand on shows it too.
    desk.crowd();
    for turn in 0..6 {
        desk.many("mine", &mut mine, turn * 100);
        for value in 0..SAVES {
            desk.tell(&mut theirs, turn * 100 + 50 + value);
            there.save(&mut other, "theirs", &mut theirs).unwrap();
        }
        if turn == 4 {
            there.forget_results(&mut other).unwrap();
        }
        if turn % 2 == 1 {
            // Then nothing of what it wrote stands in the log of SQLite any more.
            let done = rusqlite::Connection::open(&file).unwrap().query_row(
                "PRAGMA wal_checkpoint(TRUNCATE)",
                [],
                |r| r.get::<_, i64>(0),
            );
            assert_eq!(done, Ok(0));
        }
        desk.many("mine", &mut mine, turn * 100 + 70);
        desk.audit("theirs").unwrap();
        desk.audit("mine").unwrap();
        let held = desk.sessions.held(&desk.repo).unwrap();
        assert!(held > 0 && held <= 1_500, "{held}");
    }
}
/// With little room each save drops rows of the other session, and has to count them.
#[test]
fn what_is_dropped_of_another_session_is_counted_there() {
    let mut desk = Desk::new(1_500);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    for turn in 0..6 {
        desk.many("theirs", &mut theirs, turn * 100);
        desk.many("mine", &mut mine, turn * 100 + 50);
        desk.audit("theirs").unwrap();
        desk.audit("mine").unwrap();
        let held = desk.sessions.held(&desk.repo).unwrap();
        assert!(held > 0 && held <= 1_500, "{held}");
    }
}
#[test]
fn a_refused_save_leaves_what_the_next_one_needs() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    let strict = Sessions::of(&mut desk.repo, Bytes, ROOMY).unwrap();
    let strict = strict.with_most_written(1);
    desk.tell(&mut mine, 9);
    let refused = strict.save(&mut desk.repo, "mine", &mut mine);
    assert!(
        matches!(refused, Err(Failed::Store(Failure::Graph(Error::Limit)))),
        "{refused:?}"
    );
    desk.many("mine", &mut mine, 100);
    desk.audit("mine").unwrap();
    desk.sessions.forget_results(&mut desk.repo).unwrap();
    desk.many("mine", &mut mine, 200);
    desk.audit("mine").unwrap();
}
/// Each of these can move pages or hide what was written, so the next save reads all.
#[test]
fn whatever_makes_the_pages_uncertain_costs_a_whole_read() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    assert!(desk.repo.has_map());
    let file = desk.dir.join("graph");
    let other = rusqlite::Connection::open(&file).unwrap();
    for sql in [
        "VACUUM",
        "PRAGMA wal_checkpoint(TRUNCATE)",
        "PRAGMA wal_checkpoint(RESTART)",
        "UPDATE knotrail_derived SET turn=turn",
        "CREATE TABLE more(x)",
        "DROP TABLE more",
    ] {
        let run = other
            .prepare(sql)
            .unwrap()
            .query([])
            .unwrap()
            .next()
            .map(drop);
        run.unwrap();
        // An old entry is lost at the same time, and only a whole read finds that.
        let is_noticed =
            sql != "PRAGMA wal_checkpoint(RESTART)" && sql != "PRAGMA wal_checkpoint(TRUNCATE)";
        let mut lost = None;
        if is_noticed {
            let hide = "UPDATE knotrail_log SET number=-3 WHERE session=1 AND number=3";
            lost = Some(other.execute(hide, []).unwrap());
        }
        desk.tell(&mut mine, 1);
        let saved = desk.save("mine", &mut mine);
        if lost.is_some() {
            assert!(matches!(saved, Err(Failed::Unread(_))), "{sql}: {saved:?}");
            let show = "UPDATE knotrail_log SET number=3 WHERE session=1 AND number=-3";
            assert_eq!(other.execute(show, []).unwrap(), 1);
            desk.save("mine", &mut mine).unwrap();
        } else {
            saved.unwrap();
        }
        desk.many("mine", &mut mine, 50);
        assert!(desk.repo.has_map(), "{sql}");
    }
}
/// An old entry that was lost without any sign is found before the log grew by a third.
#[test]
fn a_lost_old_entry_is_found_within_one_round() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    // The log has to be longer than what each save reads anyway.
    for value in 0..4_000 {
        desk.tell(&mut mine, value);
    }
    desk.save("mine", &mut mine).unwrap();
    desk.many("mine", &mut mine, 0);
    assert!(desk.repo.has_map());
    let old = 4_000 + SAVES;
    let damage = "UPDATE knotrail_log SET digest=zeroblob(32) WHERE session=1 AND number=2100";
    desk.repo.hurt_unseen(damage, []);
    let mut saves = 0;
    let refused = loop {
        for _ in 0..50 {
            desk.tell(&mut mine, 5);
        }
        match desk.save("mine", &mut mine) {
            Ok(()) => saves += 1,
            Err(refused) => break refused,
        }
        assert!(desk.repo.has_map());
        assert!(saves * 50 * 3 <= old, "{saves}");
    };
    assert!(matches!(refused, Failed::Unread(_)), "{refused:?}");
    // Otherwise each save has read everything.
    assert!(saves > 1, "{saves}");
    // It stays refused, and also for whoever begins there.
    assert!(desk.save("mine", &mut mine).is_err());
    let saved = desk
        .sessions
        .open(&desk.repo, "mine", Given, &desk.store, Options::DEFAULT);
    assert!(saved.is_err());
}
/// If the pages are not certain, the own log is read whole at that save, and not in rounds.
#[test]
fn an_unsure_save_finds_a_lost_old_entry_at_once() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    for value in 0..4_000 {
        desk.tell(&mut mine, value);
    }
    desk.save("mine", &mut mine).unwrap();
    desk.many("mine", &mut mine, 0);
    assert!(desk.repo.has_map());
    let damage = "UPDATE knotrail_log SET digest=zeroblob(32) WHERE session=1 AND number=2100";
    desk.repo.hurt_unseen(damage, []);
    // The stretch does not come by there.
    desk.tell(&mut mine, 5);
    desk.save("mine", &mut mine).unwrap();
    desk.repo.doubt_next_save();
    desk.tell(&mut mine, 5);
    let refused = desk.save("mine", &mut mine);
    assert!(matches!(refused, Err(Failed::Unread(_))), "{refused:?}");
}
/// Declares one occurrence anew at each tick.
struct Learns;
impl Operations for Learns {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
impl Evolve for Learns {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let body = Body::new("Given", 1 + value, &[]).unwrap();
        vec![Edit::PutNode(2 + value % 40, body)]
    }
}
/// Each check reads the whole file. A sound one needs it only for new tables.
#[test]
fn a_sound_file_is_not_checked_whatever_is_saved_and_published() {
    // The second capacity has results dropped at nearly every save.
    for capacity in [ROOMY, 4_000] {
        let mut desk = Desk::new(capacity);
        let mut store = desk.repo.load(Verify::Now).unwrap();
        let graph = Graph::open(&desk.store, desk.tip).unwrap();
        let mut learner = Evolution::new(Learns, &graph, Options::DEFAULT).unwrap();
        let mut mine = desk.begin();
        let (mut looked, mut mapped) = ([0; 2], 0);
        for n in 0..600 {
            for tick in 0..if n % 50 == 49 { 200 } else { 1 } {
                learner.observe(&mut store, [(1, 1000 * n + tick)]).unwrap();
            }
            let saved = &desk.sessions;
            saved
                .save_evolution(&mut desk.repo, "learner", &mut learner)
                .unwrap();
            desk.tell(&mut mine, n);
            desk.save("mine", &mut mine).unwrap();
            mapped += u32::from(desk.repo.has_map());
            if n % 7 == 0 {
                let body = Body::new("Given", 9000 + n, &[]).unwrap();
                let beside = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
                let note = Note {
                    kind: "beside".into(),
                    data: vec![n as u8; 5000],
                };
                let to = format!("beside {n}");
                desk.repo.publish(&to, &beside, &[note]).unwrap();
            }
            if n % 90 == 89 {
                desk.sessions.forget_results(&mut desk.repo).unwrap();
            }
            if n % 250 == 249 {
                let now = desk.repo.load(Verify::OnRead).unwrap();
                desk.repo.compact(&now, &[], 1 << 20).unwrap();
            }
            let [all, mut strange] = desk.repo.looked();
            if n == 0 {
                // Whoever makes the tables of the sessions has the file checked, and so has
                // the first save for the two that are optional.
                assert_eq!(strange, 2);
                strange = 0;
            }
            looked = [looked[0] + all, looked[1] + strange];
        }
        println!("{capacity}: {looked:?} looks, a map after {mapped} of 600 saves");
        assert!(mapped > 300 && looked[0] > 600, "{mapped} {looked:?}");
        assert_eq!(looked[1], 0);
        desk.audit("mine").unwrap();
    }
}
/// v0.9.0 has neither table. The first save makes both and has the whole file checked, and
/// none after it does.
#[test]
fn a_file_of_before_is_checked_once_when_it_gets_its_new_tables() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    let file = desk.dir.join("graph");
    let has = || {
        let find = "SELECT count(*) FROM sqlite_schema
            WHERE name IN ('knotrail_doubt','knotrail_dropped')";
        let db = rusqlite::Connection::open(&file).unwrap();
        db.query_row(find, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(has(), 2);
    let old = rusqlite::Connection::open(&file).unwrap();
    old.execute_batch("DROP TABLE knotrail_doubt; DROP TABLE knotrail_dropped")
        .unwrap();
    drop(old);
    desk.repo = Repository::open(&file, Durability::System).unwrap();
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bytes, ROOMY).unwrap());
    let opened = desk
        .sessions
        .open(&desk.repo, "mine", Given, &desk.store, Options::DEFAULT);
    let mut mine = opened.unwrap().unwrap();
    desk.repo.looked();
    desk.tell(&mut mine, 100);
    desk.save("mine", &mut mine).unwrap();
    assert_eq!(desk.repo.looked(), [1, 1]);
    assert_eq!(has(), 2);
    // Looking from outside ends the map, so nobody does until the end.
    (0..10).for_each(|n| desk.many("mine", &mut mine, 200 + n));
    assert!(desk.repo.has_map());
    let [all, strange] = desk.repo.looked();
    assert!(all > 20 && strange == 0, "{all} {strange}");
}
/// What the broken operation makes of the same.
struct Broken;
impl Operations for Broken {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        Given.version()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0) + 1_000_000)
    }
    fn identity(&self, value: &u64) -> Pin {
        Given.identity(value)
    }
}
/// Two sessions have another value of the same cause. The save that meets it drops the rows
/// of the other one, whose count it did not read at its beginning.
#[test]
fn a_contradiction_changes_the_count_of_a_session_that_was_not_read() {
    let mut desk = Desk::new(ROOMY);
    let mut theirs = desk.begin();
    desk.many("theirs", &mut theirs, 0);
    desk.many("theirs", &mut theirs, 7_000);
    let mut mine = Session::new(Broken, &desk.graph(), Options::DEFAULT).unwrap();
    let results = |desk: &Desk| -> i64 {
        let count = |tx: &rusqlite::Transaction<'_>| {
            let count = "SELECT count(*) FROM knotrail_result";
            tx.query_row(count, [], |r| r.get(0)).map_err(Failure::from)
        };
        desk.repo.read(count).unwrap()
    };
    let mut met = 0;
    for value in (500..540).chain(7_000..7_008) {
        mine.observe(&desk.graph(), [(1, value)]).unwrap();
        // Then only the counts of the results and of the own session are read.
        let is_part = desk.repo.has_map();
        let before = results(&desk);
        desk.sessions
            .save(&mut desk.repo, "mine", &mut mine)
            .unwrap();
        if value >= 7_000 {
            assert!(is_part && results(&desk) == before - 1, "{value}");
            met += 1;
        }
        desk.audit("theirs").unwrap();
        desk.audit("mine").unwrap();
    }
    assert_eq!(met, SAVES);
    // Whoever reads all counts finds what is there.
    let sum = desk.repo.read(held).unwrap();
    desk.repo = Repository::open(&desk.dir.join("graph"), Durability::System).unwrap();
    assert_eq!(desk.repo.read(held).unwrap(), sum);
    assert!(desk.repo.read(tables::damage).unwrap().is_none());
    let opened = desk
        .sessions
        .open(&desk.repo, "theirs", Given, &desk.store, Options::DEFAULT);
    let mut opened = opened.unwrap().unwrap();
    assert_eq!(opened.value(8, 1), None);
    opened.settle(&desk.graph()).unwrap();
    assert_eq!(opened.value(8, 1), Some(&7_000));
}
/// It has pages in it that never were in the file, and may lack others.
#[test]
fn a_map_made_in_a_transaction_that_is_taken_back_is_forgotten() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    // Then the next save makes a new one.
    desk.sessions.forget_results(&mut desk.repo).unwrap();
    assert!(!desk.repo.has_map());
    let begun = mine.ticks();
    desk.tell(&mut mine, 1);
    desk.repo.refuse_next_save();
    let refused = desk.save("mine", &mut mine);
    let is = matches!(refused, Err(Failed::Store(Failure::Graph(Error::Limit))));
    assert!(is, "{refused:?}");
    assert!(!desk.repo.has_map());
    // One that was there before a refused save is still right.
    desk.many("mine", &mut mine, 100);
    assert!(desk.repo.has_map());
    desk.tell(&mut mine, 1);
    desk.repo.refuse_next_save();
    assert!(desk.save("mine", &mut mine).is_err());
    assert!(desk.repo.has_map());
    desk.many("mine", &mut mine, 200);
    assert_eq!(mine.ticks(), begun + 2 + 2 * SAVES);
    desk.audit("mine").unwrap();
}
/// Whatever else this repository writes is looked at too, a publish for example.
#[test]
fn an_old_entry_that_another_call_wrote_over_is_noticed_at_once() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    for value in 0..4_000 {
        desk.tell(&mut mine, value);
    }
    desk.save("mine", &mut mine).unwrap();
    desk.many("mine", &mut mine, 0);
    assert!(desk.repo.has_map());
    let harmless = "UPDATE knotrail_derived SET turn=turn";
    desk.repo
        .transact(|tx| Ok(tx.execute(harmless, [])?))
        .unwrap();
    assert!(desk.repo.has_map());
    let damage = "UPDATE knotrail_log SET digest=zeroblob(32) WHERE session=1 AND number=2100";
    desk.repo
        .transact(|tx| Ok(tx.execute(damage, [])?))
        .unwrap();
    desk.tell(&mut mine, 1);
    let refused = desk.save("mine", &mut mine);
    assert!(matches!(refused, Err(Failed::Unread(_))), "{refused:?}");
}
/// Behind the last entry no walk that ends there comes past.
#[test]
fn a_row_behind_the_end_is_refused_at_once() {
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    let copy = "INSERT INTO knotrail_log SELECT session,99,digest,entry FROM knotrail_log
        WHERE session=1 AND number=3";
    desk.repo.hurt_unseen(copy, []);
    assert!(desk.repo.has_map());
    desk.tell(&mut mine, 1);
    let refused = desk.save("mine", &mut mine);
    assert!(matches!(refused, Err(Failed::Unread(_))), "{refused:?}");
}
/// A table that is forgotten here can be written over without a save that says so.
#[test]
fn every_table_is_looked_after_by_a_save_or_said_not_to_be() {
    // These can be made again.
    let derived = [
        "knotrail_derived",
        "knotrail_doubt",
        "knotrail_dropped",
        "knotrail_placed",
        "knotrail_result",
        "knotrail_tick",
    ];
    // No save has ever read these again: the graphs, whose objects are named by their
    // digests, the lists under the seal, and the checkpoints, without which a log is whole.
    let others = [
        "knotrail_checkpoint",
        "knotrail_feature",
        "knotrail_head",
        "knotrail_meta",
        "knotrail_note",
        "knotrail_pack",
        "knotrail_part",
        "knotrail_segment",
        "knotrail_sum",
    ];
    let mut desk = Desk::new(ROOMY);
    let mut mine = desk.begin();
    desk.many("mine", &mut mine, 0);
    let names: Vec<String> = desk
        .repo
        .read(|tx| {
            let all = "SELECT name FROM sqlite_schema WHERE type='table'
                AND name NOT LIKE 'sqlite_%' ORDER BY name";
            let mut find = tx.prepare(all)?;
            let names = find.query_map([], |r| r.get(0))?;
            names
                .collect::<rusqlite::Result<_>>()
                .map_err(Failure::from)
        })
        .unwrap();
    let looked_after = Table::ALL.map(Table::name);
    for name in &names {
        let name = name.as_str();
        let count = [&looked_after[..], &derived, &others]
            .iter()
            .filter(|all| all.contains(&name))
            .count();
        assert_eq!(count, 1, "say in which of these {name} is");
    }
    assert!(looked_after
        .iter()
        .all(|one| names.iter().any(|name| name == one)));
}
/// With too large a number every later save drops more than it needs.
#[test]
fn a_save_that_drops_every_result_leaves_no_bytes_counted() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.many("mine", &mut mine, 100);
    let done: Result<(), Failed> = desk.repo.read(|tx| {
        let before = held(tx)?;
        assert!(before > 0);
        guarded(tx, Start::Healthy, |gate| {
            let mut ledger = Ledger::open_for(gate, Some(1), Some(before as i64))?;
            ledger.forget()?;
            assert_eq!((ledger.close()?, held(tx)?), (0, 0));
            Ok(())
        })
    });
    done.unwrap();
}
/// A save that is not sure of its pages reads no less than one that knows nothing.
#[test]
fn an_unsure_save_reads_the_counts_of_all_sessions_too() {
    let mut desk = Desk::new(ROOMY);
    let (mut mine, mut theirs) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.crowd();
    desk.many("mine", &mut mine, 100);
    desk.learn_pages(&mut mine);
    desk.repo.hurt_unseen(
        "UPDATE knotrail_derived SET turn=turn+1 WHERE session=1",
        [],
    );
    // A save that is sure does not look there, and none of this is evidence.
    desk.many("mine", &mut mine, 200);
    assert!(desk.audit("theirs").is_err());
    desk.repo.doubt_next_save();
    // Not one more, since the next one has no map and reads everything.
    desk.tell(&mut mine, 1);
    desk.save("mine", &mut mine).unwrap();
    // It met the damage and dropped what it speaks of, as the first save of all does.
    desk.audit("theirs").unwrap();
}
/// The own log and the list are whole then, and so is every count.
#[test]
fn a_lost_entry_of_another_session_on_a_page_that_is_written_is_refused() {
    let mut desk = Desk::new(ROOMY);
    let (mut theirs, mut mine) = (desk.begin(), desk.begin());
    desk.many("theirs", &mut theirs, 0);
    desk.many("mine", &mut mine, 100);
    let lost = desk.take("knotrail_log", "session=1 AND number=3");
    assert!(desk.repo.has_map());
    desk.tell(&mut mine, 1);
    let refused = desk.save("mine", &mut mine);
    assert!(matches!(refused, Err(Failed::Unread(_))), "{refused:?}");
    // The file is sound, so others go on, and nobody checks all of it for each try.
    assert!(desk.repo.is_checked());
    desk.tell(&mut theirs, 2);
    assert!(desk.save("theirs", &mut theirs).is_err());
    assert!(desk.repo.is_checked());
    desk.give(&lost);
    desk.many("mine", &mut mine, 200);
    assert!(!desk.repo.is_checked());
    desk.audit("theirs").unwrap();
}
