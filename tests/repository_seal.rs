#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What names things in a repository cannot change or get lost without a refusal,
//! and a whole repository is never refused.
#[allow(dead_code)]
mod saved;
#[path = "stored/seal.rs"]
mod seal;
mod stored;

use knotrail::{
    compute::{
        tables::{self, Failed, SessionRow},
        Session, Sessions,
    },
    ordered2::*,
    Error, Pin,
};
use rusqlite::{Connection, TransactionBehavior};
use saved::{graph, observed, Bytes, Sums};
use std::{fs, io, path::Path, sync::Arc};
use stored::*;

const PUPIL: &str = "pupil";
const WHY: &str = "why";

fn note(kind: &str, text: &str) -> Note {
    let (kind, data) = (kind.into(), text.as_bytes().to_vec());
    Note { kind, data }
}
/// Two branches, a pack, segments, notes and a saved session.
struct Desk {
    sample: Sample,
    scratch: Scratch,
    /// What the session runs on.
    runs: Pin,
}
impl Desk {
    fn new(name: &str) -> Self {
        let (mut sample, scratch) = (Sample::new(), Scratch::new(name));
        let mut repo = sample.publish(&scratch.file());
        let runs = graph(&mut sample.store);
        repo.compact(&sample.store, &[runs], LIMIT).unwrap();
        repo.branch_at("runs", runs, &sample.store).unwrap();
        let notes = ["one", "two"].map(|text| note(WHY, text));
        repo.add_notes(&notes).unwrap();
        repo.add_notes(&[note("other", "three")]).unwrap();
        let desk = Self {
            sample,
            scratch,
            runs,
        };
        desk.save(&mut repo, PUPIL, &mut desk.session([1, 2]));
        desk
    }
    fn session<const N: usize>(&self, values: [u64; N]) -> Session<Sums> {
        observed(&Graph::open(&self.sample.store, self.runs).unwrap(), values)
    }
    fn save(&self, repo: &mut Repository, name: &str, session: &mut Session<Sums>) {
        let sessions = Arc::new(Sessions::of(repo, Bytes, 1 << 20).unwrap());
        sessions.save(repo, name, session).unwrap();
    }
    fn open(&self) -> Repository {
        quick(&self.scratch.file()).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.file()).unwrap()
    }
    fn run(&self, sql: &str) {
        self.db().execute_batch(sql).unwrap();
    }
}
fn look(repo: &Repository, file: &Path, name: &str) -> Result<Option<SessionRow>, Failed> {
    let mut db = Connection::open(file).unwrap();
    let tx = db.transaction().unwrap();
    tables::look(&tx, &repo.lineage(), name)
}
fn damaged<T: std::fmt::Debug>(out: Result<T, Failure>) -> Damage {
    match out {
        Err(Failure::Damaged(part)) => part,
        other => panic!("{other:?}"),
    }
}

// ---- Damage ----

const CHANGES: [(&str, Damage); 14] = [
    (
        "UPDATE knotrail_head SET branch='sidf' WHERE branch='side'",
        Damage::Branches,
    ),
    (
        "DELETE FROM knotrail_head WHERE branch='side'",
        Damage::Branches,
    ),
    ("DELETE FROM knotrail_head", Damage::Branches),
    (
        "UPDATE knotrail_head SET commits=commits+1 WHERE branch='side'",
        Damage::Branches,
    ),
    (
        "UPDATE knotrail_head SET tip=(SELECT tip FROM knotrail_head WHERE branch='main')
      WHERE branch='side'",
        Damage::Branches,
    ),
    (
        "INSERT INTO knotrail_head SELECT 'new',tip,commits,digest FROM knotrail_head
      WHERE branch='side'",
        Damage::Branches,
    ),
    ("DELETE FROM knotrail_note WHERE sequence=2", Damage::Notes),
    ("DELETE FROM knotrail_note", Damage::Notes),
    (
        "UPDATE knotrail_note SET kind='whz' WHERE sequence=1",
        Damage::Notes,
    ),
    (
        "UPDATE knotrail_note SET sequence=9 WHERE sequence=1",
        Damage::Notes,
    ),
    ("DELETE FROM knotrail_session", Damage::Sessions),
    ("UPDATE knotrail_session SET name='pupim'", Damage::Sessions),
    (
        "UPDATE knotrail_session SET digest=zeroblob(32)",
        Damage::Sessions,
    ),
    ("DROP TABLE knotrail_session", Damage::Sessions),
];
/// Each time only what asks for that table is refused. The commits are whole, and
/// whoever kept the pin of one gets at it.
#[test]
fn a_damaged_list_is_refused_and_commits_open_by_their_pins() {
    let desk = Desk::new("damaged");
    let whole = |out: bool, part, is| assert_eq!(out, part != is, "{part:?}");
    for (sql, part) in CHANGES {
        let copy = desk.scratch.copy("damaged-copy");
        let file = copy.file();
        Connection::open(&file).unwrap().execute_batch(sql).unwrap();
        let mut repo = quick(&file).unwrap();
        // By a pin.
        let store = repo.load(Verify::Now).unwrap();
        let tip = desk.sample.main.pin();
        assert_eq!(verify_history(&store, tip, LIMIT), Ok(2), "{sql}");
        Graph::open(&repo.load(Verify::OnRead).unwrap(), tip).unwrap();
        // By a name that is there, one that was, and one that never was.
        for name in [MAIN, SIDE, "never"] {
            whole(repo.head(name).is_ok(), part, Damage::Branches);
            whole(repo.commits(name).is_ok(), part, Damage::Branches);
        }
        whole(repo.branches().is_ok(), part, Damage::Branches);
        for kind in [WHY, "other", "never"] {
            whole(repo.notes(kind).is_ok(), part, Damage::Notes);
        }
        for name in [PUPIL, "never"] {
            whole(look(&repo, &file, name).is_ok(), part, Damage::Sessions);
        }
        assert_eq!(damaged(repo.check_heads(&store, LIMIT)), part, "{sql}");
        // Nothing is dropped or copied, and no name is given a second time.
        let before = seen(&file);
        if part != Damage::Notes {
            assert_eq!(damaged(repo.compact(&store, &[], LIMIT)), part, "{sql}");
        }
        assert_eq!(damaged(repo.backup(&backup_in(&copy.0))), part, "{sql}");
        if part == Damage::Branches {
            for name in [SIDE, "never"] {
                if repo.branch_at(name, tip, &store).is_ok() {
                    panic!("{sql}: {name}");
                }
            }
        }
        assert_eq!(seen(&file), before, "{sql}");
    }
}
fn seen(file: &Path) -> Vec<i64> {
    let db = Connection::open(file).unwrap();
    let tables = ["head", "note", "segment", "pack", "sum"];
    let count = |table| {
        let sql = format!("SELECT count(*) FROM knotrail_{table}");
        db.query_row(&sql, [], |r| r.get(0)).unwrap()
    };
    tables.map(count).to_vec()
}
/// What the repository says about itself is needed for everything.
#[test]
fn nothing_opens_if_the_repository_itself_is_damaged() {
    let desk = Desk::new("itself");
    for sql in [
        "UPDATE knotrail_meta SET lineage=copy",
        "UPDATE knotrail_meta SET copy=zeroblob(32)",
        "UPDATE knotrail_meta SET digest=zeroblob(32)",
        "DELETE FROM knotrail_meta",
        "INSERT INTO knotrail_meta SELECT * FROM knotrail_meta",
        "UPDATE knotrail_sum SET rows=rows+1 WHERE part='notes'",
        "UPDATE knotrail_sum SET sum=zeroblob(32) WHERE part='heads'",
        "DELETE FROM knotrail_sum WHERE part='sessions'",
        "DELETE FROM knotrail_feature",
        "UPDATE knotrail_feature SET need='none'",
        "UPDATE knotrail_pack SET objects=objects+1",
        "DELETE FROM knotrail_pack",
    ] {
        let copy = desk.scratch.copy("itself-copy");
        let file = copy.file();
        let mut open = desk_open(&file);
        Connection::open(&file).unwrap().execute_batch(sql).unwrap();
        assert_eq!(damaged(quick(&file)), Damage::Repository, "{sql}");
        let looked = Repository::look(&file, |_| Ok(()));
        assert_eq!(damaged(looked), Damage::Repository, "{sql}");
        // Whoever had it open sees it with the next call, and writes nothing.
        assert_eq!(damaged(open.head(MAIN)), Damage::Repository, "{sql}");
        let added = open.add_notes(&[note(WHY, "new")]);
        assert_eq!(damaged(added), Damage::Repository, "{sql}");
    }
}
fn desk_open(file: &Path) -> Repository {
    quick(file).unwrap()
}
/// A list that should be there and is not, with a right digest around it.
#[test]
fn a_missing_sum_is_damage_and_an_unknown_one_is_refused_by_name() {
    let desk = Desk::new("parts");
    for (sql, is_unknown) in [
        ("DELETE FROM knotrail_sum WHERE part='heads'", false),
        ("DELETE FROM knotrail_sum WHERE part='sessions'", false),
        ("DELETE FROM knotrail_feature", false),
        (
            "INSERT INTO knotrail_sum VALUES('gone',0,zeroblob(32))",
            true,
        ),
    ] {
        let copy = desk.scratch.copy("parts-copy");
        let db = Connection::open(copy.file()).unwrap();
        db.execute_batch(sql).unwrap();
        seal::seal_meta(&db);
        match quick(&copy.file()) {
            Err(Failure::Io(e)) if is_unknown => {
                assert_eq!(e.kind(), io::ErrorKind::Unsupported);
                assert!(e.to_string().contains("gone"), "{e}");
            }
            out => assert_eq!(damaged(out), Damage::Repository, "{sql}"),
        }
        // A feature that this version does not know is named first.
        if is_unknown {
            let add = "INSERT INTO knotrail_feature VALUES('letting-go',1,'read')";
            db.execute_batch(add).unwrap();
            seal::seal_meta(&db);
            let told = quick(&copy.file()).unwrap_err().to_string();
            assert!(told.contains("letting-go"), "{told}");
        }
    }
}
/// The whole row as it was before a branch moved. Only the sum can tell. The
/// damage stays visible when the branch is moved on, since nobody makes the sum again.
#[test]
fn an_older_row_is_noticed_and_never_sealed() {
    let desk = Desk::new("older");
    desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_head");
    let mut repo = desk.open();
    repo.publish(MAIN, &desk.sample.next, &[]).unwrap();
    desk.run("REPLACE INTO knotrail_head SELECT * FROM kept WHERE branch='main'");
    assert_eq!(damaged(repo.head(MAIN)), Damage::Branches);
    repo.publish(MAIN, &desk.sample.next, &[]).unwrap();
    assert_eq!(damaged(repo.head(MAIN)), Damage::Branches);
    assert_eq!(damaged(repo.head(SIDE)), Damage::Branches);
    // A session: here the row says what the log does not, and the next one could not.
    desk.run("CREATE TABLE before AS SELECT * FROM knotrail_session");
    desk.save(&mut repo, "second", &mut desk.session([3]));
    desk.run("DELETE FROM knotrail_session WHERE name='second'");
    let found = look(&repo, &desk.scratch.file(), "second");
    let Err(Failed::Store(failure)) = found else {
        panic!("{found:?}")
    };
    assert_eq!(damaged::<()>(Err(failure)), Damage::Sessions);
}
/// Whoever moves a branch reads only its row, and that has a digest of its own.
#[test]
fn a_damaged_branch_is_not_moved() {
    let desk = Desk::new("moved");
    let mut repo = desk.open();
    desk.run("UPDATE knotrail_head SET commits=commits+1 WHERE branch='main'");
    let moved = repo.publish(MAIN, &desk.sample.next, &[]);
    assert_eq!(damaged(moved), Damage::Branches);
    let tip = desk.db().query_row(
        "SELECT tip FROM knotrail_head WHERE branch='main'",
        [],
        |row| row.get::<_, Pin>(0),
    );
    assert_eq!(tip.unwrap(), desk.sample.main.pin());
}
/// Names are in an index too. One of the two is changed, and the answer is what is
/// in the table or a refusal, but not that there is none.
#[test]
fn a_name_that_changed_in_an_index_alone_does_not_hide_the_row() {
    let desk = Desk::new("index");
    let repo = desk.open();
    let file = desk.scratch.file();
    let ask = |repo: &Repository| {
        (
            look(repo, &file, PUPIL).unwrap(),
            repo.notes("other").unwrap(),
        )
    };
    let expected = ask(&repo);
    assert!(expected.0.is_some() && expected.1.len() == 1);
    let lineage = repo.lineage();
    drop(repo);
    let whole = fs::read(&file).unwrap();
    let mut outcomes = [0, 0];
    for (name, is_session) in [(PUPIL, true), ("other", false)] {
        let places = whole.windows(name.len()).enumerate();
        for (at, _) in places.filter(|(_, bytes)| *bytes == name.as_bytes()) {
            let mut bytes = whole.clone();
            bytes[at + 1] ^= 1;
            fs::write(&file, bytes).unwrap();
            let Ok(repo) = quick(&file) else { continue };
            assert_eq!(repo.lineage(), lineage);
            let is_found = match is_session {
                true => look(&repo, &file, name)
                    .map(|row| assert_eq!(row, expected.0))
                    .is_ok(),
                false => repo
                    .notes(name)
                    .map(|notes| assert_eq!(notes, expected.1))
                    .is_ok(),
            };
            outcomes[usize::from(is_found)] += 1;
        }
    }
    println!("{} refused, {} found", outcomes[0], outcomes[1]);
    assert!(outcomes[0] >= 2 && outcomes[1] >= 2);
}

// ---- Rows that are out of order ----

/// Exchange two rows on the only page of a table. All of them are there, so the sum
/// fits, but a search for one of them can go past it.
fn exchange(file: &Path, table: &str, (i, j): (usize, usize)) {
    const PAGE: usize = 4096;
    /// Of a page that has no page below it. Behind it are the places of the rows.
    const HEADER: usize = 8;
    let db = Connection::open(file).unwrap();
    let root = "SELECT rootpage FROM sqlite_schema WHERE name=?1";
    let root: i64 = db.query_row(root, [table], |r| r.get(0)).unwrap();
    let root = usize::try_from(root).unwrap();
    drop(db);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[PAGE * (root - 1)..][..PAGE];
    assert!(usize::from(page[4]) > j, "too few rows in {table}");
    for byte in 0..2 {
        page.swap(HEADER + 2 * i + byte, HEADER + 2 * j + byte);
    }
    fs::write(file, bytes).unwrap();
}
const PAIRS: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];

/// A publication is there or it is refused, and never only acknowledged.
#[test]
fn a_branch_that_a_write_does_not_find_is_never_said_to_have_moved() {
    let mut refused = 0;
    for pair in PAIRS {
        let desk = Desk::new("order-moved");
        exchange(&desk.scratch.file(), "knotrail_head", pair);
        let tips = || {
            let db = desk.db();
            let mut all = db.prepare("SELECT tip FROM knotrail_head").unwrap();
            let all = all.query_map([], |r| r.get::<_, Pin>(0)).unwrap();
            all.map(Result::unwrap).collect::<Vec<_>>()
        };
        let before = tips();
        let next = &desk.sample.next;
        match desk.open().publish(MAIN, next, &[]) {
            Ok(_) => assert!(tips().contains(&next.pin()), "{pair:?}"),
            out => {
                assert_eq!(damaged(out), Damage::Branches, "{pair:?}");
                assert_eq!(tips(), before, "{pair:?}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0);
}
#[test]
fn a_list_that_is_out_of_order_is_refused() {
    for pair in PAIRS {
        for (table, part) in [
            ("knotrail_head", Damage::Branches),
            ("knotrail_note", Damage::Notes),
            ("knotrail_session", Damage::Sessions),
        ] {
            let desk = Desk::new("order-read");
            let file = desk.scratch.file();
            let mut repo = desk.open();
            desk.save(&mut repo, "second", &mut desk.session([3]));
            desk.save(&mut repo, "third", &mut desk.session([4]));
            let store = repo.load(Verify::Now).unwrap();
            drop(repo);
            exchange(&file, table, pair);
            let repo = desk.open();
            let at = format!("{table} {pair:?}");
            let asked = match part {
                Damage::Branches => repo.branches().map(drop),
                Damage::Notes => repo.notes(WHY).map(drop),
                _ => match look(&repo, &file, PUPIL) {
                    Err(Failed::Store(failure)) => Err(failure),
                    out => panic!("{at}: {out:?}"),
                },
            };
            assert_eq!(damaged(asked), part, "{at}");
            assert_eq!(damaged(repo.check_heads(&store, LIMIT)), part, "{at}");
            let to = backup_in(&desk.scratch.0);
            assert_eq!(damaged(repo.backup(&to).map(drop)), part, "{at}");
        }
    }
}

// ---- Every bit ----

type Answer = (
    Pin,
    Pin,
    Vec<(String, Pin)>,
    Vec<Vec<u8>>,
    Option<SessionRow>,
    usize,
);
fn answer(file: &Path) -> Result<Answer, String> {
    let read = |repo: &Repository| {
        let store = repo.load(Verify::Now)?;
        let branches = repo.branches()?;
        let mut commits = 0;
        for (_, tip) in &branches {
            commits += verify_history(&store, *tip, LIMIT)?;
        }
        Ok((
            repo.lineage(),
            repo.copy(),
            branches,
            repo.notes(WHY)?,
            commits,
        ))
    };
    let (lineage, copy, branches, notes, commits) =
        Repository::look(file, read).map_err(|e| e.to_string())?;
    let mut db = Connection::open(file).map_err(|e| e.to_string())?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let row = tables::look(&tx, &lineage, PUPIL).map_err(|e| e.to_string())?;
    Ok((lineage, copy, branches, notes, row, commits))
}
/// Each change is refused somewhere, or changes no answer.
#[test]
fn no_changed_bit_gives_another_answer() {
    let desk = Desk::new("bits");
    let file = desk.scratch.file();
    let whole = fs::read(&file).unwrap();
    assert!(!desk.scratch.0.join("graph-wal").exists());
    let expected = answer(&file).unwrap();
    let step = amount(41, 1) as usize;
    let bits = (0..whole.len() * 8).filter(|bit| whole[bit / 8] != 0 || bit % 1024 == 0);
    let (mut refused, mut same) = (0, 0);
    for bit in bits.step_by(step) {
        let mut bytes = whole.clone();
        bytes[bit / 8] ^= 1 << (bit % 8);
        fs::write(&file, bytes).unwrap();
        match answer(&file) {
            Ok(found) => {
                assert!(found == expected, "bit {bit}: {found:?}");
                same += 1;
            }
            Err(_) => refused += 1,
        }
        // What SQLite left beside a file that it could not read.
        for left in ["graph-wal", "graph-shm", "graph-journal"] {
            _ = fs::remove_file(desk.scratch.0.join(left));
        }
    }
    println!("{refused} refused, {same} the same");
    assert!(refused > 100 && same > 0);
}

// ---- Whole repositories ----

/// Two have it open and write in turn. After every step the sums are those that come
/// out if they are made from nothing.
#[test]
fn two_who_write_in_turn_keep_the_sums() {
    let desk = Desk::new("turns");
    let file = desk.scratch.file();
    let (mut one, mut other) = (desk.open(), desk.open());
    let mut store = one.load(Verify::Now).unwrap();
    let mut tip = desk.sample.main.pin();
    for n in 0..40 {
        let repo = if n % 2 == 0 { &mut one } else { &mut other };
        let next = commit(&store, &[tip], &[put(3, n)]).unwrap();
        let notes = [note(WHY, &format!("{}", n / 3))];
        repo.publish(MAIN, &next, &notes).unwrap();
        seal::check_file(&file);
        // Somebody was faster.
        assert!(repo.publish(MAIN, &next, &notes).is_err());
        seal::check_file(&file);
        tip = next.admit(&mut store).unwrap();
        let (value, name) = (n as u64, format!("pupil {}", n % 5));
        match n {
            0..5 => desk.save(repo, &name, &mut desk.session([value])),
            5..10 => _ = repo.branch(&name, MAIN).unwrap(),
            20 | 21 => _ = repo.compact(&store, &[], LIMIT).unwrap(),
            _ => assert!(repo.branch(SIDE, MAIN).is_err()),
        }
        seal::check_file(&file);
        assert_eq!(one.head(MAIN).unwrap(), Some(tip));
        assert_eq!(other.branches().unwrap(), one.branches().unwrap());
    }
    assert_eq!(one.notes(WHY).unwrap().len(), 2 + 14);
    let copy = one.backup(&backup_in(&desk.scratch.0)).unwrap();
    seal::check_file(&backup_in(&desk.scratch.0));
    assert_eq!(copy.branches().unwrap(), one.branches().unwrap());
    let (new, branches) = (desk.scratch.0.join("new"), one.branches().unwrap());
    let twice = [note(WHY, "one"), note(WHY, "one"), note("x", "one")];
    Repository::restore(&new, &store, &branches, &twice, LIMIT).unwrap();
    seal::check_file(&new);
}
/// Whoever reads has one moment, whatever others write until then.
#[test]
fn a_reader_is_not_refused_because_somebody_writes() {
    let desk = Desk::new("moment");
    let file = desk.scratch.file();
    let mut writer = desk.open();
    let mut wrote = false;
    let read = Repository::look(&file, |repository| {
        let before = heads(repository);
        if !wrote {
            wrote = true;
            writer
                .publish(MAIN, &desk.sample.next, &[note(WHY, "new")])
                .unwrap();
            writer.branch("new", MAIN).unwrap();
        }
        assert_eq!(heads(repository), before);
        assert_eq!(
            repository.head("new")?.is_some(),
            before.contains_key("new")
        );
        Ok((before, repository.notes(WHY)?.len()))
    });
    let (found, notes) = read.unwrap();
    assert!([(3, 2), (4, 3)].contains(&(found.len(), notes)));
    // Many at once.
    std::thread::scope(|scope| {
        let write = scope.spawn(|| {
            for n in 0..200 {
                writer.add_notes(&[note("many", &n.to_string())]).unwrap();
                writer.branch(&n.to_string(), MAIN).unwrap();
            }
        });
        let reader = desk.open();
        while !write.is_finished() {
            assert!(reader.head(MAIN).unwrap().is_some());
            let notes = reader.notes("many").unwrap().len();
            let branches = reader.branches().unwrap().len();
            assert!(branches + 1 >= notes);
        }
        write.join().unwrap();
    });
    seal::check_file(&file);
}
/// By an error, by the caller, and only back to a savepoint.
#[test]
fn what_is_undone_takes_the_sums_along() {
    let desk = Desk::new("undone");
    let file = desk.scratch.file();
    let mut repo = desk.open();
    // It fails when the head has moved and before anything is committed.
    desk.run(
        "CREATE TRIGGER full BEFORE UPDATE OF digest ON knotrail_meta
         BEGIN SELECT RAISE(ABORT,'full'); END",
    );
    let new = [note(WHY, "new")];
    assert!(repo.publish(MAIN, &desk.sample.next, &new).is_err());
    assert!(repo.branch("new", MAIN).is_err());
    desk.run("DROP TRIGGER full");
    seal::check_file(&file);
    assert_eq!(repo.head(MAIN).unwrap(), Some(desk.sample.main.pin()));

    let (mut db, lineage) = (desk.db(), repo.lineage());
    let save = |tx: &rusqlite::Transaction<'_>, name: &str| {
        _ = tables::save(tx, &lineage, name, &Bytes, &desk.session([5]), None).unwrap();
        seal::check(tx);
    };
    for is_kept in [false, true] {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate);
        let tx = tx.unwrap();
        save(&tx, "first");
        tx.execute_batch("SAVEPOINT back").unwrap();
        save(&tx, "second");
        tx.execute_batch("ROLLBACK TO back").unwrap();
        seal::check(&tx);
        save(&tx, "third");
        match is_kept {
            true => tx.commit().unwrap(),
            false => tx.rollback().unwrap(),
        }
        seal::check_file(&file);
        let is_there = |name| look(&repo, &file, name).unwrap().is_some();
        let found = ["first", "second", "third"].map(is_there);
        assert_eq!(found, [is_kept, false, is_kept]);
    }
    repo.publish(MAIN, &desk.sample.next, &new).unwrap();
    seal::check_file(&file);
}
/// A database that is no repository has nothing that says what it has to hold.
#[test]
fn sessions_elsewhere_have_no_sum() {
    let desk = Desk::new("elsewhere");
    let mut db = Connection::open(desk.scratch.0.join("elsewhere")).unwrap();
    let tx = db.transaction().unwrap();
    tables::create(&tx).unwrap();
    _ = tables::save(&tx, &[7; 32], PUPIL, &Bytes, &desk.session([5]), None).unwrap();
    assert!(tables::look(&tx, &[7; 32], PUPIL).unwrap().is_some());
    assert!(tables::look(&tx, &[7; 32], "never").unwrap().is_none());
}

/// Without the mark in its header the file still has the tables of a repository. So
/// nobody takes it for a database without sums, where a lost session looks as if it
/// had never been.
#[test]
fn a_repository_without_its_mark_does_not_lose_a_session_silently() {
    for loss in [
        "",
        "DELETE FROM knotrail_session",
        "DROP TABLE knotrail_session",
    ] {
        let desk = Desk::new("mark");
        let mut repo = desk.open();
        let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
        let store = repo.load(Verify::Now).unwrap();
        desk.run(&format!("PRAGMA application_id=0; {loss}"));
        let Err(Failed::Store(looked)) = sessions.look(&repo, PUPIL) else {
            panic!("{loss}");
        };
        assert_eq!(damaged::<()>(Err(looked)), Damage::Repository, "{loss}");
        let packed = repo.compact(&store, &[], LIMIT);
        assert_eq!(damaged(packed), Damage::Repository, "{loss}");
        assert_eq!(damaged(repo.head(MAIN)), Damage::Repository, "{loss}");
        // The same through a connection of somebody else.
        let found = look(&repo, &desk.scratch.file(), PUPIL);
        assert!(!matches!(found, Ok(None)), "{loss}");
        let mut db = desk.db();
        let tx = db.transaction().unwrap();
        let new = desk.session([5]);
        let saved = tables::save(&tx, &repo.lineage(), "new", &Bytes, &new, None);
        assert!(saved.is_err(), "{loss}");
    }
}

// ---- What a failed call may remove ----

fn packs(desk: &Desk) -> Vec<String> {
    let names = fs::read_dir(&desk.scratch.0).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut packs: Vec<_> = names.filter(|name| name.ends_with(".pack")).collect();
    packs.sort();
    packs
}
const LOSS: &str = "DELETE FROM knotrail_pack";
const FULL: &str = "CREATE TRIGGER full BEFORE INSERT ON knotrail_pack
     BEGIN SELECT RAISE(ABORT,'full'); END";
/// The row that names a pack is lost, with or without a seal that says so. The file
/// holds the only copy, and a call that would have made the same one fails.
#[test]
fn a_failed_publication_removes_no_pack_that_was_there() {
    for (loss, is_sealed) in [("", false), (LOSS, false), (LOSS, true)] {
        let desk = Desk::new("again");
        let mut repo = desk.open();
        let next = &desk.sample.next;
        repo.publish_packed(MAIN, next, &[]).unwrap();
        let before = packs(&desk);
        desk.run(loss);
        if is_sealed {
            seal::seal_meta(&desk.db());
        }
        match repo.publish_packed(MAIN, next, &[]) {
            Err(Failure::Graph(Error::Stale)) => assert!(is_sealed || loss.is_empty()),
            out => assert_eq!(damaged(out), Damage::Repository),
        }
        assert_eq!(packs(&desk), before, "{loss} {is_sealed}");
    }
}
#[test]
fn a_failed_compaction_removes_no_pack_that_was_there() {
    for (loss, is_sealed) in [("", false), (LOSS, false), (LOSS, true)] {
        let desk = Desk::new("compact-again");
        let mut repo = desk.open();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact(&store, &[], LIMIT).unwrap();
        let before = packs(&desk);
        desk.run(&format!("{loss}; {FULL}"));
        if is_sealed {
            seal::seal_meta(&desk.db());
        }
        match repo.compact(&store, &[], LIMIT) {
            Err(Failure::Database(e)) => assert!(e.to_string().contains("full"), "{e}"),
            out => assert_eq!(damaged(out), Damage::Repository),
        }
        assert_eq!(packs(&desk), before, "{loss} {is_sealed}");
    }
}
/// What the call itself has made goes, unless the repository is damaged. Then nobody
/// can say what is needed, and a file too many does no harm.
#[test]
fn a_failed_call_removes_what_it_made_and_nothing_if_there_is_damage() {
    let desk = Desk::new("own");
    let mut repo = desk.open();
    let before = packs(&desk);
    desk.run(FULL);
    let next = &desk.sample.next;
    assert!(repo.publish_packed(MAIN, next, &[]).is_err());
    assert_eq!(packs(&desk), before);
    desk.run("DROP TRIGGER full; UPDATE knotrail_sum SET rows=rows+1 WHERE part='notes'");
    let out = repo.publish_packed(MAIN, next, &[]);
    assert_eq!(damaged(out), Damage::Repository);
    let after = packs(&desk);
    assert_eq!(after.len(), before.len() + 1);
    assert!(before.iter().all(|pack| after.contains(pack)));
}

// ---- Kinds of notes ----

/// Nobody can say today what a later version would take for the engine's word.
#[test]
fn kinds_of_the_engine_are_refused_by_name() {
    let desk = Desk::new("kinds");
    let mut repo = desk.open();
    let packs = repo.unreferenced().unwrap();
    let ours = [note(WHY, "new"), note("knotrail.released", "x")];
    let next = &desk.sample.next;
    let new = desk.scratch.0.join("new");
    for out in [
        repo.add_notes(&ours),
        repo.publish(MAIN, next, &ours).map(drop),
        repo.publish_packed(MAIN, next, &ours).map(drop),
        Repository::restore(&new, &desk.sample.store, &[], &ours, LIMIT),
    ] {
        let told = out.as_ref().unwrap_err().to_string();
        assert!(told.contains("knotrail.released"), "{told}");
        assert!(matches!(out, Err(Failure::Reserved(kind)) if kind == "knotrail.released"));
    }
    assert!(!new.exists());
    assert_eq!(repo.unreferenced().unwrap(), packs);
    assert_eq!(repo.notes(WHY).unwrap().len(), 2);
    repo.add_notes(&[note("knotrail", "x"), note("a knotrail.x", "x")])
        .unwrap();
    assert_eq!(repo.notes("knotrail.released").unwrap().len(), 0);
    assert!(matches!(
        repo.branch("never", "nowhere"),
        Err(Failure::Graph(Error::Missing))
    ));
}
