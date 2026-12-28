//! An audit of a file whose pages are damaged, which the rows need not show.
use knotrail::{compute::Sessions, ordered2::*, Pin};
use serde_json::Value as Json;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
    sync::Arc,
};

#[path = "../../tests/stored/named.rs"]
mod named;
#[allow(dead_code)]
#[path = "../../tests/saved/mod.rs"]
mod saved;
#[path = "../../tests/stored/mod.rs"]
mod stored;

use named::*;
use stored::*;

const PARTS: &str = "knotrail_part";
const NOTES: &str = "knotrail_note";
const PAGE: usize = 4096;

fn audit(file: &Path) -> Output {
    audit_of(file, &[])
}
fn audit_of(file: &Path, commit: &[&str]) -> Output {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_knotrail"));
    let tool = tool.arg("audit").arg(file).args(commit).arg("99");
    tool.output().unwrap()
}
/// A commit that takes more pages than a tree without an inner page has.
fn large(store: &Store<'_>, parent: Pin, id: u64) -> Commit {
    let bytes: Vec<u8> = (0..60_000u64).map(|i| ((i * i * id) >> 7) as u8).collect();
    let body = Body::new("Op", 1, &[("bytes", Value::Bytes(&bytes))]).unwrap();
    commit(store, &[parent], &[Edit::PutNode(id, body)]).unwrap()
}
/// A pack, free pages, and parts and notes. All of it is in the file itself.
fn fill(file: &Path, store: &mut Store<'static>, roots: &[Pin]) {
    let mut repo = quick(file).unwrap();
    for id in [1001, 1002, 1003] {
        let tip = repo.head(MAIN).unwrap().unwrap();
        let next = large(store, tip, id);
        repo.publish(MAIN, &next, &[note(WHY, "large")]).unwrap();
        next.admit(store).unwrap();
        if id == 1002 {
            repo.compact(store, roots, LIMIT).unwrap();
        }
    }
    assert!(!repo.packs().unwrap().is_empty());
    drop(repo);
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}
fn number(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0, |all, byte| all << 8 | usize::from(*byte))
}
/// One bit of the number of a page that the list of free pages names.
fn free_list(file: &Path) {
    let mut bytes = fs::read(file).unwrap();
    let trunk = (number(&bytes[32..36]) - 1) * PAGE;
    assert!(number(&bytes[36..40]) > 1 && number(&bytes[trunk + 4..trunk + 8]) > 0);
    bytes[trunk + 11] ^= 1;
    fs::write(file, bytes).unwrap();
}
fn files(dir: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let all = fs::read_dir(dir).unwrap().map(Result::unwrap);
    let mut all: Vec<_> = all
        .map(|entry| (entry.file_name(), fs::read(entry.path()).unwrap()))
        .collect();
    all.sort();
    all
}
fn check(whole: &Scratch, revisions: usize) {
    let out = audit(&whole.file());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(Repository::check_file(&whole.file()).unwrap(), [""; 0]);
    let said: Json = serde_json::from_slice(&out.stdout).unwrap();
    let names: Vec<&String> = said.as_object().unwrap().keys().collect();
    assert_eq!(names, ["branches", "format", "revisions"]);
    assert_eq!(said["revisions"], revisions);

    let foreign = |file: &Path| {
        let (parts, notes) = (page_of(file, PARTS).start, page_of(file, NOTES).end / PAGE);
        let mut bytes = fs::read(file).unwrap();
        // The last page below an inner one is in its header.
        assert_eq!(bytes[parts], 5);
        bytes[parts + 8..parts + 12].copy_from_slice(&(notes as u32).to_be_bytes());
        fs::write(file, bytes).unwrap();
    };
    let double = |file: &Path| double_child(file, PARTS, (0, 1));
    // Every commit is still read with the first one.
    type Damaging<'a> = (&'a str, &'a dyn Fn(&Path), bool);
    let damages: [Damaging; 3] = [
        ("free list", &free_list, true),
        ("page of another table", &foreign, false),
        ("page that is there twice", &double, false),
    ];
    for (at, damage, is_all) in damages {
        let copy = whole.copy("damaged");
        damage(&copy.file());
        let was = files(&copy.0);
        let out = audit(&copy.file());
        assert_eq!(out.status.code(), Some(1), "{at}");
        assert!(was == files(&copy.0), "{at}: it was written to");
        let of_one = audit_of(&copy.file(), &[MAIN]);
        assert_eq!(of_one.status.code(), Some(1), "{at}");
        let said = String::from_utf8(out.stderr).unwrap();
        println!("{at}: {said}");
        assert!(out.stdout.is_empty(), "{at}");
        assert!(
            said.contains("is damaged. SQLite finds:\n  "),
            "{at}: {said}"
        );
        assert_eq!(
            !said.contains("The rest of the audit: "),
            is_all,
            "{at}: {said}"
        );
        let places = [
            "Write nothing more",
            "backup",
            "Repository::recover",
            "Repository::restore",
        ];
        let places = places.map(|what| said.rfind(what).expect(what));
        assert!(places.is_sorted(), "{at}: {said}");
        assert!(said.lines().count() < 12, "{at}: {said}");
    }
}
#[test]
fn an_audit_finds_damaged_pages_in_a_repository_of_graphs() {
    let mut sample = Sample::new();
    let scratch = Scratch::new("damaged-graphs");
    drop(sample.publish(&scratch.file()));
    fill(&scratch.file(), &mut sample.store, &[]);
    check(&scratch, 6);
}
#[test]
fn an_audit_finds_damaged_pages_beside_a_saved_session() {
    let mut desk = Desk::new("damaged-session");
    fill(&desk.scratch.file(), &mut desk.sample.store, &[]);
    let sessions = "SELECT count(*) FROM knotrail_session";
    let count: i64 = desk.db().query_row(sessions, [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1);
    check(&desk.scratch, 7);
}
/// SQLite finds nothing in any of these, and every commit is whole.
#[test]
fn an_audit_names_the_session_that_is_damaged() {
    const LOG: &str = "knotrail_log SET entry";
    const TICK: &str = "knotrail_tick SET content";
    const RESULT: &str = "knotrail_result SET value";
    const TALLY: &str = "knotrail_derived SET sum";
    const CHECKPOINT: &str = "knotrail_checkpoint SET content";
    let desk = Desk::new("damaged-content");
    let (mut repo, graph) = (
        desk.open(),
        Graph::open(&desk.sample.store, desk.runs).unwrap(),
    );
    let sessions = Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap();
    let sessions = Arc::new(sessions);
    let store = repo.load(Verify::Now).unwrap();
    let opened = sessions.open(&repo, PUPIL, saved::Sums, &store, saved::LIMITS);
    let mut session = opened.unwrap().unwrap();
    session.observe(&graph, [(1, 3)]).unwrap();
    sessions.save(&mut repo, PUPIL, &mut session).unwrap();
    let checkpoint = session.checkpoint(&graph, &saved::Bytes).unwrap();
    sessions
        .save_checkpoint(&mut repo, PUPIL, &mut session, &checkpoint)
        .unwrap();
    drop((sessions, repo));
    let whole = &desk.scratch;
    let out = audit(&whole.file());
    assert!(out.status.success(), "{out:?}");

    for what in [LOG, TICK, RESULT, TALLY, CHECKPOINT] {
        let (table, column) = what.split_once(" SET ").unwrap();
        let copy = whole.copy("damaged-content-act");
        let db = rusqlite::Connection::open(copy.file()).unwrap();
        let first = format!("SELECT {column} FROM {table} WHERE length({column})>0");
        let was: Vec<u8> = db.query_row(&first, [], |r| r.get(0)).unwrap();
        let mut now = was.clone();
        *now.last_mut().unwrap() ^= 1;
        let set = format!("UPDATE {what}=?2 WHERE {column}=?1");
        assert!(db.execute(&set, [was, now]).unwrap() > 0);
        drop(db);
        assert_eq!(Repository::check_file(&copy.file()).unwrap(), [""; 0]);
        let was = files(&copy.0);
        let out = audit(&copy.file());
        assert_eq!(out.status.code(), Some(1), "{table}");
        assert!(out.stdout.is_empty(), "{table}");
        let said = String::from_utf8(out.stderr).unwrap();
        println!("{table}: {said}");
        assert!(said.contains(&format!("{PUPIL:?}")), "{table}: {said}");
        assert!(was == files(&copy.0), "{table}: it was written to");
    }
    // Only time is lost with results that nobody kept.
    let mut repo = desk.open();
    let sessions = Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap();
    sessions.forget_results(&mut repo).unwrap();
    drop((sessions, repo));
    let out = audit(&whole.file());
    assert!(out.status.success(), "{out:?}");
}
