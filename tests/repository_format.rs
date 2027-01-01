#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! What a repository says about itself, and what is refused because of it.
#[path = "stored/seal.rs"]
mod seal;
mod stored;

use knotrail::{ordered2::*, Error};
use rusqlite::{params, Connection};
use seal::change;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use stored::*;

fn ask<T: rusqlite::types::FromSql>(file: &Path, sql: &str) -> T {
    let db = Connection::open(file).unwrap();
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}
fn refusal<T>(out: Result<T, Failure>) -> (io::ErrorKind, String) {
    match out.err().expect("a refusal") {
        Failure::Io(e) => (e.kind(), e.to_string()),
        other => panic!("{other:?}"),
    }
}
/// Both ways to open it give the same refusal.
fn refused(file: &Path) -> (io::ErrorKind, String) {
    let opened = refusal(quick(file));
    assert_eq!(refusal(Repository::look(file, |_| Ok(()))), opened);
    assert!(opened.1.contains(file.to_str().unwrap()), "{opened:?}");
    opened
}
fn published(name: &str) -> (Sample, Scratch) {
    let (sample, scratch) = (Sample::new(), Scratch::new(name));
    drop(sample.publish(&scratch.file()));
    (sample, scratch)
}
fn packs_in(dir: &Path) -> BTreeSet<String> {
    let names = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name());
    let names = names.map(|name| name.into_string().unwrap());
    names.filter(|name| name.ends_with(".pack")).collect()
}

// ---- Who it is ----

#[test]
fn a_backup_keeps_the_lineage_and_is_another_copy() {
    let (sample, scratch) = published("lineage");
    let repo = quick(&scratch.file()).unwrap();
    assert_ne!(repo.lineage(), repo.copy());
    assert_ne!(repo.lineage(), [0; 32]);
    let copy = repo.backup(&backup_in(&scratch.0)).unwrap();
    assert_eq!(copy.lineage(), repo.lineage());
    assert_ne!(copy.copy(), repo.copy());
    let again = copy.backup(&scratch.0.join("again")).unwrap();
    assert_eq!(again.lineage(), repo.lineage());
    assert!(![repo.copy(), copy.copy()].contains(&again.copy()));
    assert_eq!(check_all(&again).unwrap(), sample.before());
    // It stays the same for whoever opens it later.
    assert_eq!(quick(&scratch.file()).unwrap().copy(), repo.copy());
    let other = Repository::create(&scratch.0.join("other"), Durability::System).unwrap();
    assert_ne!(other.lineage(), repo.lineage());
}
#[test]
fn an_unfinished_repository_is_refused_and_not_empty() {
    let (_, scratch) = published("unfinished");
    change(&scratch.file(), "UPDATE knotrail_meta SET state=0");
    let (kind, what) = refused(&scratch.file());
    assert_eq!(kind, io::ErrorKind::Interrupted);
    assert!(what.contains("unfinished"), "{what}");
}
#[test]
fn another_program_and_another_format_are_told_apart() {
    let (_, scratch) = published("other");
    let file = scratch.file();
    assert_eq!(ask::<i64>(&file, "PRAGMA application_id"), 0x4b54_524c);
    change(&file, "UPDATE knotrail_meta SET format=1");
    let (kind, what) = refused(&file);
    assert_eq!(kind, io::ErrorKind::Unsupported);
    assert!(what.contains("format 1,"), "{what}");
    change(
        &file,
        "UPDATE knotrail_meta SET format=2; PRAGMA application_id=7",
    );
    let (kind, what) = refused(&file);
    assert_eq!(kind, io::ErrorKind::Unsupported);
    assert!(what.contains("not a repository"), "{what}");
    let db = Connection::open(&file).unwrap();
    let nobody = "PRAGMA application_id=1263817292; DELETE FROM knotrail_meta";
    db.execute_batch(nobody).unwrap();
    assert!(quick(&file).is_err());
}
#[test]
fn files_of_older_versions_are_refused_by_name() {
    let scratch = Scratch::new("older");
    let file = scratch.file();
    fs::write(&file, include_bytes!("data/published-0.4.2.db")).unwrap();
    let pin = "03041ff5326826f382bf52cd8ffebccc77b08926e7dfe85bd3463e51547976a0";
    let pack = scratch.0.join(format!("graph.{pin}.pack"));
    fs::write(pack, include_bytes!("data/published-0.4.2.pack")).unwrap();
    let before = fs::read(&file).unwrap();
    let (kind, what) = refused(&file);
    assert_eq!(kind, io::ErrorKind::Unsupported);
    for said in [
        "older format",
        "v0.4 to v0.8",
        "knotrail-convert converts it",
    ] {
        assert!(what.contains(said), "{what}");
    }
    let what = |file: &Path| Repository::recognise(file).unwrap();
    assert_eq!(what(&file), Recognised::Older);
    assert_eq!(fs::read(&file).unwrap(), before);
    drop(Repository::create(&scratch.0.join("new"), Durability::System).unwrap());
    assert_eq!(what(&scratch.0.join("new")), Recognised::Repository);
    let other = scratch.0.join("other");
    let db = Connection::open(&other).unwrap();
    db.execute_batch("CREATE TABLE t(x)").unwrap();
    assert_eq!(what(&other), Recognised::Other);
}
#[test]
fn saved_sessions_of_older_versions_are_refused_by_name() {
    for saved in [
        &include_bytes!("data/saved-0.4.2.db")[..],
        include_bytes!("data/saved-0.7.7.db"),
    ] {
        let scratch = Scratch::new("saved");
        let file = scratch.file();
        fs::write(&file, saved).unwrap();
        let (kind, what) = refused(&file);
        assert_eq!(kind, io::ErrorKind::Unsupported);
        for said in ["sessions saved by v0.4 to v0.8", "v0.7.7 reads it"] {
            assert!(what.contains(said), "{what}");
        }
        assert_eq!(Repository::recognise(&file).unwrap(), Recognised::Sessions);
        // Nor does making a new one there touch it.
        assert!(Repository::create(&file, Durability::System).is_err());
        assert_eq!(fs::read(&file).unwrap(), saved);
    }
}

// ---- What a stopped process left ----

/// Every file of a directory, with its bytes.
fn content(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let paths = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    paths
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect()
}
/// Whatever is tried with a file, nothing in its directory changes, appears or goes.
/// Returns what opening says.
fn untouched(file: &Path, what: Option<Recognised>) -> String {
    let dir = file.parent().unwrap();
    let elsewhere = Scratch::new("untouched-elsewhere");
    let good = Repository::create(&elsewhere.file(), Durability::System).unwrap();
    let before = content(dir);
    let is_same = |after: &str| assert!(content(dir) == before, "{after} left a trace");
    let mut said = String::new();
    for _ in 0..2 {
        assert_eq!(Repository::recognise(file).ok(), what);
        is_same("recognise");
        said = Repository::look(file, |_| Ok(())).unwrap_err().to_string();
        is_same("look");
        let opened = Repository::open(file, Durability::Device).unwrap_err();
        is_same("open");
        assert_eq!(opened.to_string(), said);
        assert!(!said.contains("Repository::"), "{said}");
        assert!(Repository::create(file, Durability::Device).is_err());
        is_same("create");
        assert!(good.backup(file).is_err());
        is_same("backup");
    }
    said
}
const LEFT: [&[u8]; 2] = [
    include_bytes!("data/left-0.8.0.db"),
    include_bytes!("data/left-0.8.0.log"),
];
/// A database and its log as a process leaves them that is killed.
fn left(name: &str, [database, log]: [&[u8]; 2]) -> Scratch {
    let scratch = Scratch::new(name);
    fs::write(scratch.file(), database).unwrap();
    fs::write(scratch.0.join("graph-wal"), log).unwrap();
    scratch
}
/// The same files with the index of the log, which another process has made.
fn with_index(from: &Scratch, name: &str) -> Scratch {
    let to = Scratch::new(name);
    let db = Connection::open(from.file()).unwrap();
    let count = "SELECT count(*) FROM sqlite_schema";
    db.query_row(count, [], |_| Ok(())).unwrap();
    for (path, bytes) in content(&from.0) {
        fs::write(to.0.join(path.file_name().unwrap()), bytes).unwrap();
    }
    assert!(to.0.join("graph-shm").exists());
    to
}
#[test]
fn saved_sessions_keep_the_log_that_a_stopped_process_left() {
    // Here the database does not say what it is. Only its log does.
    let made = Scratch::new("left-made");
    let db = Connection::open(made.file()).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE compute_session(name TEXT);")
        .unwrap();
    let [database, log] = ["graph", "graph-wal"].map(|name| fs::read(made.0.join(name)).unwrap());
    for (name, files) in [("left", LEFT), ("left-in-log", [&database, &log])] {
        let index = with_index(
            &left(&format!("{name}-from"), files),
            &format!("{name}-index"),
        );
        for scratch in [left(name, files), index] {
            let said = untouched(&scratch.file(), Some(Recognised::Sessions));
            assert!(said.contains("sessions saved by v0.4 to v0.8"), "{said}");
        }
    }
    // The tests of the command line do the same while another process has it open.
}
#[test]
fn an_older_repository_and_a_foreign_file_keep_their_log_too() {
    for (table, what, says) in [
        ("ordered2_head", Recognised::Older, "knotrail-convert"),
        ("shop", Recognised::Other, "not a repository"),
    ] {
        let live = Scratch::new("left-other-live");
        let db = Connection::open(live.file()).unwrap();
        let sql = format!("PRAGMA journal_mode=WAL; CREATE TABLE {table}(x);");
        db.execute_batch(&sql).unwrap();
        let files = ["graph", "graph-wal"].map(|name| fs::read(live.0.join(name)).unwrap());
        let scratch = left("left-other", [&files[0], &files[1]]);
        let said = untouched(&scratch.file(), Some(what));
        assert!(said.contains(says), "{said}");
    }
}
/// Nobody is told to open a file that opening refuses.
#[test]
fn a_check_and_a_recovery_refuse_an_older_file_as_opening_does() {
    let live = Scratch::new("left-checked-live");
    let db = Connection::open(live.file()).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ordered2_head(x);")
        .unwrap();
    let older = ["graph", "graph-wal"].map(|name| fs::read(live.0.join(name)).unwrap());
    for (files, says) in [
        (LEFT, "sessions saved by v0.4 to v0.8"),
        ([&older[0][..], &older[1]], "knotrail-convert"),
    ] {
        let scratch = left("left-checked", files);
        let file = scratch.file();
        let before = content(&scratch.0);
        let opened = refusal(quick(&file));
        assert!(opened.1.contains(says), "{opened:?}");
        assert_eq!(refusal(Repository::check_file(&file)), opened);
        #[cfg(feature = "compute")]
        assert_eq!(refusal(Repository::check_sessions(&file)), opened);
        let new = Scratch::new("left-checked-new");
        let recovered = Repository::recover(&file, &new.file()).map(drop);
        assert_eq!(refusal(recovered), opened);
        assert!(content(&new.0).is_empty());
        assert!(content(&scratch.0) == before);
    }
}
/// What a stopped process leaves while it creates a repository, with its first page
/// written and not yet committed.
fn begun(number: &str) -> [Vec<u8>; 2] {
    let live = Scratch::new("left-begun-live");
    let db = Connection::open(live.file()).unwrap();
    db.execute_batch(&format!(
        "PRAGMA cache_size=1; BEGIN IMMEDIATE; PRAGMA application_id={number}; CREATE TABLE more(x);"
    ))
    .unwrap();
    db.execute_batch("INSERT INTO more VALUES(zeroblob(500000))")
        .unwrap();
    ["graph", "graph-journal"].map(|name| fs::read(live.0.join(name)).unwrap())
}
/// A loss of power while creating can keep the name of the journal and lose that of the
/// file. Nothing is in that journal, so the repository can be created again. It can also
/// keep the file without its beginning. Then nobody can tell whose it is, so it stays, and
/// the refusal says what to do.
#[test]
fn creating_goes_on_after_a_loss_of_power() {
    let [_, journal] = begun("7");
    let header = &journal[..512];
    assert_eq!(header[16..20], [0; 4], "there were no pages before");
    for header in [header, &[0; 512], &header[..100]] {
        let scratch = Scratch::new("begun-nameless");
        fs::write(scratch.0.join("graph-journal"), header).unwrap();
        drop(Repository::create(&scratch.file(), Durability::System).unwrap());
        complete(&scratch.file());
        assert!(!scratch.0.join("graph-journal").exists());
    }
    for kept in [0, 512, 4096] {
        let scratch = Scratch::new("begun-torn");
        let mut file = vec![0; 8192];
        file[4096 - kept..4096].fill(if kept == 4096 { 0 } else { 9 });
        fs::write(scratch.file(), &file).unwrap();
        fs::write(scratch.0.join("graph-journal"), header).unwrap();
        let (kind, _) = refused(&scratch.file());
        assert_eq!(kind, io::ErrorKind::Interrupted);
        let (kind, what) = refusal(Repository::create(&scratch.file(), Durability::System));
        assert_eq!(kind, io::ErrorKind::Interrupted);
        assert!(what.contains("delete the file and its journal"), "{what}");
        for name in ["graph", "graph-journal"] {
            fs::remove_file(scratch.0.join(name)).unwrap();
        }
        drop(Repository::create(&scratch.file(), Durability::System).unwrap());
        complete(&scratch.file());
    }
}
/// Any page in a journal can be the only copy of it, and a file that begins like one of
/// another program is not taken.
#[test]
fn creating_takes_no_journal_that_holds_a_page_and_no_file_of_others() {
    let [other, journal] = begun("7");
    let live = Scratch::new("left-page-live");
    let db = Connection::open(live.file()).unwrap();
    db.execute_batch("CREATE TABLE more(x); BEGIN IMMEDIATE; INSERT INTO more VALUES(1);")
        .unwrap();
    db.execute_batch("PRAGMA cache_size=1; INSERT INTO more VALUES(zeroblob(500000));")
        .unwrap();
    let pages = fs::read(live.0.join("graph-journal")).unwrap();
    assert!(pages.len() > 512 && pages[16..20] != [0; 4]);
    for files in [(None, &pages), (Some(&other), &journal)] {
        let scratch = Scratch::new("left-page");
        if let Some(file) = files.0 {
            fs::write(scratch.file(), file).unwrap();
        }
        fs::write(scratch.0.join("graph-journal"), files.1).unwrap();
        untouched(&scratch.file(), None);
    }
    // Zeros where a file should begin are no reason to take it if the journal has pages.
    let scratch = Scratch::new("left-page-torn");
    fs::write(scratch.file(), [0; 8192]).unwrap();
    fs::write(scratch.0.join("graph-journal"), &pages).unwrap();
    let before = content(&scratch.0);
    assert!(Repository::create(&scratch.file(), Durability::System).is_err());
    assert!(content(&scratch.0) == before);
}
/// SQLite removes the log of a database that is empty or not there.
#[test]
fn a_log_whose_database_is_lost_stays() {
    let scratch = left("left-alone", [b"", LEFT[1]]);
    let said = untouched(&scratch.file(), None);
    assert!(said.contains("beside it is a log"), "{said}");
    fs::remove_file(scratch.file()).unwrap();
    let said = untouched(&scratch.file(), None);
    assert!(said.contains("no such file"), "{said}");
}
/// Opening would undo what a stopped process had begun, down to nothing if that was
/// to create the file.
#[test]
fn a_foreign_file_keeps_its_journal() {
    const TABLE: &str = "CREATE TABLE compute_session(data);";
    const MUCH: &str = "PRAGMA cache_size=1; BEGIN IMMEDIATE;";
    const FILL: &str = "INSERT INTO compute_session VALUES(zeroblob(500000));";
    for (sql, says) in [
        ([TABLE, MUCH, FILL].concat(), "the program that wrote it"),
        ([MUCH, TABLE, FILL].concat(), "while it created the file"),
    ] {
        let live = Scratch::new("left-journal-live");
        let db = Connection::open(live.file()).unwrap();
        db.execute_batch(&sql).unwrap();
        let scratch = Scratch::new("left-journal");
        for (path, bytes) in content(&live.0) {
            fs::write(scratch.0.join(path.file_name().unwrap()), bytes).unwrap();
        }
        assert!(fs::metadata(scratch.file()).unwrap().len() > 0);
        assert!(scratch.0.join("graph-journal").exists());
        let said = untouched(&scratch.file(), None);
        assert!(said.contains(says), "{said}");
        // Nor is the journal lost if the database is.
        fs::remove_file(scratch.file()).unwrap();
        untouched(&scratch.file(), None);
    }
}
/// What a later version may write. The format and a feature can be only in the log, and
/// the table that names the format can be another one.
#[test]
fn a_repository_of_a_later_version_keeps_its_log() {
    const OTHER_TABLE: &str = "ALTER TABLE knotrail_meta RENAME COLUMN format TO later";
    const LATER: &str = "UPDATE knotrail_meta SET format=3";
    const FEATURE: &str = "INSERT INTO knotrail_feature VALUES('later',1,'read')";
    const EMPTY: &str = "PRAGMA wal_checkpoint(TRUNCATE)";
    const MORE: &str = "CREATE TABLE more(x)";
    for (change, says) in [
        (LATER, "format 3,"),
        (FEATURE, "without the feature later"),
        (OTHER_TABLE, ""),
    ] {
        for is_in_log in [true, false] {
            let (_, live) = published("later-live");
            let db = Connection::open(live.file()).unwrap();
            db.execute_batch(change).unwrap();
            if change == FEATURE {
                seal::seal(&db);
            }
            if !is_in_log {
                db.query_row(EMPTY, [], |_| Ok(())).unwrap();
                db.execute_batch(MORE).unwrap();
            }
            let (index, alone) = (Scratch::new("later-index"), Scratch::new("later-alone"));
            for (path, bytes) in content(&live.0) {
                let name = path.file_name().unwrap();
                fs::write(index.0.join(name), &bytes).unwrap();
                if name != "graph-shm" {
                    fs::write(alone.0.join(name), &bytes).unwrap();
                }
            }
            assert!(index.0.join("graph-shm").exists());
            drop(db);
            assert!(!live.0.join("graph-wal").exists());
            for scratch in [index, alone, live] {
                let said = untouched(&scratch.file(), Some(Recognised::Repository));
                assert!(said.contains(says), "{said}");
            }
        }
    }
}
/// Other paths to the same file.
fn spellings(file: &Path) -> Vec<PathBuf> {
    let (dir, name) = (file.parent().unwrap(), file.file_name().unwrap());
    let up = std::env::current_dir()
        .unwrap()
        .components()
        .skip(1)
        .count();
    let below = fs::canonicalize(dir).unwrap();
    let below = below.components().skip(1);
    let relative: PathBuf = std::iter::repeat_n("..".as_ref(), up)
        .chain(below.map(|part| part.as_os_str()))
        .collect();
    let around = dir.join("..").join(dir.file_name().unwrap()).join(name);
    let mut all = vec![file.to_path_buf(), around];
    #[cfg(unix)]
    {
        all.push(relative.join(name));
        std::os::unix::fs::symlink(file, dir.join("link")).unwrap();
        all.push(dir.join("link"));
    }
    // Only where the file system takes them for the same.
    let other_case = dir.join(name.to_str().unwrap().to_uppercase());
    if other_case.exists() {
        all.push(other_case);
    }
    all
}
/// Threads that open one repository at once, with a log to be read, do not take the
/// right to write from each other, whatever they call the file.
#[test]
fn many_threads_open_what_was_left_and_write() {
    let (sample, live) = (Sample::new(), Scratch::new("left-many-live"));
    let _repository = sample.publish(&live.file());
    for round in 0..20 {
        let scratch = Scratch::new("left-many");
        for (path, bytes) in content(&live.0) {
            fs::write(scratch.0.join(path.file_name().unwrap()), bytes).unwrap();
        }
        thread::scope(|scope| {
            for (thread, file) in spellings(&scratch.file()).into_iter().enumerate() {
                scope.spawn(move || {
                    let mut repository = quick(&file).unwrap();
                    let branch = format!("{round} {thread}");
                    repository.branch(&branch, "main").unwrap();
                });
            }
        });
    }
}
/// A repository whose writer was stopped in a transaction without a log.
fn with_journal(name: &str, change: &str) -> Scratch {
    let (_, live) = published(name);
    let db = Connection::open(live.file()).unwrap();
    db.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))
        .unwrap();
    db.execute_batch(change).unwrap();
    seal::seal(&db);
    db.execute_batch(
        "PRAGMA cache_size=1; BEGIN IMMEDIATE; CREATE TABLE more(x);
        INSERT INTO more VALUES(zeroblob(500000));",
    )
    .unwrap();
    let scratch = Scratch::new(name);
    for (path, bytes) in content(&live.0) {
        fs::write(scratch.0.join(path.file_name().unwrap()), bytes).unwrap();
    }
    assert!(scratch.0.join("graph-journal").exists());
    scratch
}
/// What to do with a journal is for the version that wrote it.
#[test]
fn only_a_repository_of_this_format_gets_its_journal_undone() {
    for change in [
        "UPDATE knotrail_meta SET format=3",
        "INSERT INTO knotrail_feature VALUES('later',1,'read')",
    ] {
        let later = with_journal("later-journal", change);
        let said = untouched(&later.file(), Some(Recognised::Repository));
        assert!(said.contains("this version can"), "{said}");
    }

    let ours = with_journal("our-journal", "");
    drop(quick(&ours.file()).unwrap());
    let tables = "SELECT count(*) FROM sqlite_schema WHERE name='more'";
    assert_eq!(ask::<i64>(&ours.file(), tables), 0);
    assert!(!ours.0.join("graph-journal").exists());
    complete(&ours.file());
}
/// Nobody can judge it then, and it is a repository without its log.
#[test]
fn a_repository_with_a_log_is_waited_for_while_another_one_has_it() {
    const HOLD: &str = "PRAGMA locking_mode=EXCLUSIVE; BEGIN IMMEDIATE; COMMIT";
    /// Longer than looking tries, and shorter than opening waits.
    const HELD: Duration = Duration::from_secs(2);
    let (sample, live) = (Sample::new(), Scratch::new("left-held-live"));
    let _repository = sample.publish(&live.file());
    let scratch = Scratch::new("left-held");
    for (path, bytes) in content(&live.0) {
        let name = path.file_name().unwrap();
        if name != "graph-shm" {
            fs::write(scratch.0.join(name), bytes).unwrap();
        }
    }
    let holder = Connection::open(scratch.file()).unwrap();
    holder.execute_batch(HOLD).unwrap();
    assert!(Repository::recognise(&scratch.file()).is_ok());
    let looked = Repository::look(&scratch.file(), |_| Ok(()));
    assert!(looked.is_err(), "nobody else can read it");
    thread::scope(|scope| {
        let opening = scope.spawn(|| quick(&scratch.file()).map(drop));
        thread::sleep(HELD);
        assert!(!opening.is_finished());
        drop(holder);
        opening.join().unwrap().unwrap();
    });
}
/// What is refused for others is still repaired for a repository.
#[test]
fn a_repository_gets_what_is_in_its_log() {
    let live = Scratch::new("left-ours-live");
    let sample = Sample::new();
    let _repository = sample.publish(&live.file());
    let scratch = Scratch::new("left-ours");
    for (path, bytes) in content(&live.0) {
        let name = path.file_name().unwrap();
        if name != "graph-shm" {
            fs::write(scratch.0.join(name), bytes).unwrap();
        }
    }
    let before = content(&scratch.0);
    let what = Repository::recognise(&scratch.file()).unwrap();
    assert_eq!(what, Recognised::Repository);
    let (kind, said) = refusal(Repository::look(&scratch.file(), |_| Ok(())));
    assert_eq!(kind, io::ErrorKind::Interrupted);
    assert!(said.contains("Repository::open repairs it"), "{said}");
    assert!(content(&scratch.0) == before);
    let repaired = quick(&scratch.file()).unwrap();
    assert_eq!(check_all(&repaired).unwrap(), sample.before());
}

// ---- Packs ----

#[test]
fn a_pack_is_named_after_its_copy_and_listed_with_its_size() {
    let (_, scratch) = published("named");
    let repo = quick(&scratch.file()).unwrap();
    let copy = repo.backup(&backup_in(&scratch.0)).unwrap();
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut expected = BTreeSet::new();
    for (name, repo) in [("graph", &repo), ("copy", &copy)] {
        let pack = repo.packs().unwrap().remove(0);
        expected.insert(format!(
            "{name}.{}.{}.pack",
            hex(&repo.copy()[..8]),
            hex(&pack.pin)
        ));
        let bytes = fs::read(&pack.path).unwrap();
        assert_eq!(pack.length, bytes.len() as u64);
        assert_eq!(pack.objects.to_le_bytes(), bytes[8..16]);
    }
    assert_eq!(packs_in(&scratch.0), expected);
}
#[test]
fn a_missing_or_cut_pack_is_noticed_when_opening() {
    let (sample, scratch) = published("cut");
    let pack = quick(&scratch.file())
        .unwrap()
        .packs()
        .unwrap()
        .remove(0)
        .path;
    let whole = fs::read(&pack).unwrap();
    let longer = [&whole[..], &[0; 8]].concat();
    for changed in [&whole[..whole.len() - 1], &longer, &[]] {
        fs::write(&pack, changed).unwrap();
        let (kind, what) = refused(&scratch.file());
        assert_eq!(kind, io::ErrorKind::InvalidData);
        assert!(what.contains(pack.to_str().unwrap()), "{what}");
    }
    fs::remove_file(&pack).unwrap();
    let (kind, what) = refused(&scratch.file());
    assert_eq!(kind, io::ErrorKind::NotFound);
    assert!(what.contains(pack.to_str().unwrap()), "{what}");
    fs::write(&pack, &whole).unwrap();
    // The row can be wrong too.
    change(
        &scratch.file(),
        "UPDATE knotrail_pack SET objects=objects+1",
    );
    let repo = quick(&scratch.file()).unwrap();
    assert!(repo.load(Verify::Now).is_err());
    assert!(repo.load_mapped(fs::read).is_err());
    let lazy = repo.load(Verify::OnRead).unwrap();
    assert!(Graph::open(&lazy, sample.first.pin()).is_err());
}
/// The files of a copy that is lost, or of a neighbour, are not offered for
/// deletion, however similar the names are.
#[test]
fn files_of_another_copy_are_never_listed() {
    let (_, scratch) = published("listed");
    let repo = quick(&scratch.file()).unwrap();
    let name = repo.packs().unwrap()[0]
        .path
        .file_name()
        .unwrap()
        .to_owned();
    let name = name.into_string().unwrap();
    let ours = name.replace(&name[name.len() - 10..], "00000.pack");
    let copy = &name[6..22];
    for other in [
        name.replace(copy, "0123456789abcdef"),
        name.replace(&format!("{copy}."), ""),
        name.replace("graph", "graph.v2"),
        format!("graph.{copy}.1.partial"),
        "graph.1-0.partial".into(),
    ] {
        fs::write(scratch.0.join(other), "of somebody else").unwrap();
    }
    assert!(repo.unreferenced().unwrap().is_empty());
    for left in [&ours, &format!("graph.{copy}.1-0.partial")] {
        fs::write(scratch.0.join(left), "left").unwrap();
    }
    assert_eq!(repo.unreferenced().unwrap().len(), 2);
}
#[test]
fn an_empty_database_beside_its_packs_is_lost() {
    let (_, scratch) = published("emptied");
    fs::write(scratch.file(), "").unwrap();
    let (kind, what) = refused(&scratch.file());
    assert_eq!(kind, io::ErrorKind::NotFound);
    assert!(what.contains("the database is lost"), "{what}");
    let created = Repository::create(&scratch.file(), Durability::System);
    assert_eq!(refusal(created).0, io::ErrorKind::AlreadyExists);
}

// ---- Features ----

#[test]
fn a_feature_is_refused_by_what_it_needs() {
    let (sample, scratch) = published("features");
    let file = scratch.file();
    let need = |need: &str| {
        let db = Connection::open(&file).unwrap();
        db.execute_batch("DELETE FROM knotrail_feature").unwrap();
        let add = "INSERT INTO knotrail_feature(name,version,need) VALUES('time-travel',3,?1)";
        db.execute(add, [need]).unwrap();
        seal::seal_meta(&db);
    };
    for unknown in ["read", "something new"] {
        need(unknown);
        let (kind, what) = refused(&file);
        assert_eq!(kind, io::ErrorKind::Unsupported);
        assert!(
            what.contains("time-travel") && what.contains("version 3"),
            "{what}"
        );
    }
    need("write");
    let looked = Repository::look(&file, check_all).unwrap();
    assert_eq!(looked, sample.before());
    let mut repo = quick(&file).unwrap();
    assert_eq!(check_all(&repo).unwrap(), sample.before());
    for work in Work::of_repository() {
        let (kind, what) = refusal(sample.act(&mut repo, work, &scratch.0));
        assert_eq!(kind, io::ErrorKind::Unsupported);
        assert!(
            what.contains("written") && what.contains("time-travel"),
            "{what}"
        );
    }
    assert_eq!(
        packs_in(&scratch.0).len(),
        1 + usize::from(!repo.unreferenced().unwrap().is_empty())
    );
    assert_eq!(heads(&repo), sample.before());
    // It can come while the repository is open, and go.
    need("none");
    sample.act(&mut repo, Work::Publish, &scratch.0).unwrap();
    need("write");
    assert!(repo.branch("new", MAIN).is_err());
    assert_eq!(heads(&repo), sample.after());
}

// ---- Heads ----

#[test]
fn a_head_says_how_many_commits_it_reaches() {
    let scratch = Scratch::new("counted");
    let mut repo = Repository::create(&scratch.file(), Durability::System).unwrap();
    let mut store = Store::new();
    let mut publish = |repo: &mut Repository, branch, commit: Commit| {
        repo.publish(branch, &commit, &[]).unwrap();
        commit.admit(&mut store).unwrap()
    };
    let nodes: Vec<_> = (1..=9).map(|id| put(id, 0)).collect();
    let first = publish(&mut repo, MAIN, commit(&Store::new(), &[], &nodes).unwrap());
    repo.branch(SIDE, MAIN).unwrap();
    let mut tips = [first, first];
    for n in 1..=5 {
        for (i, branch) in [MAIN, SIDE].into_iter().enumerate().take(n % 2 + 1) {
            let store = repo.load(Verify::OnRead).unwrap();
            let next = commit(&store, &[tips[i]], &[put(1 + i as u64, n as i64)]).unwrap();
            tips[i] = publish(&mut repo, branch, next);
        }
    }
    let commits =
        |repo: &Repository| [MAIN, SIDE, "merged", "past"].map(|b| repo.commits(b).unwrap());
    assert_eq!(commits(&repo), [Some(6), Some(4), None, None]);
    let store = repo.load(Verify::OnRead).unwrap();
    let Merged::Clean(both) = merge(&store, tips[0], tips[1], LIMIT).unwrap() else {
        panic!("a conflict")
    };
    // Shared commits count once, and the merge itself.
    repo.publish(MAIN, &both, &[]).unwrap();
    repo.branch("merged", MAIN).unwrap();
    repo.branch_at("past", tips[1], &store).unwrap();
    assert_eq!(commits(&repo), [Some(10), Some(4), Some(10), Some(4)]);
    let store = repo.load(Verify::Now).unwrap();
    repo.check_heads(&store, LIMIT).unwrap();
    let limit = repo.check_heads(&store, 9);
    assert!(matches!(limit, Err(Failure::Graph(Error::Limit))));
    drop(repo);
    change(
        &scratch.file(),
        "UPDATE knotrail_head SET commits=5 WHERE branch='side'",
    );
    let repo = quick(&scratch.file()).unwrap();
    let (kind, what) = refusal(repo.check_heads(&store, LIMIT));
    assert_eq!(kind, io::ErrorKind::InvalidData);
    assert!(what.contains("side has 4 commits and not 5"), "{what}");
}
#[test]
fn compaction_keeps_what_the_caller_names() {
    let (sample, scratch) = published("roots");
    let mut repo = quick(&scratch.file()).unwrap();
    // A commit that no branch reaches, as a session can name one.
    let mut store = repo.load(Verify::Now).unwrap();
    let tip = sample.before()[MAIN];
    let learned = commit(&store, &[tip], &[put(9, 9)]).unwrap();
    let learned = learned.admit(&mut store).unwrap();
    repo.compact(&store, &[learned], LIMIT).unwrap();
    let kept = repo.load(Verify::Now).unwrap();
    assert_eq!(verify_history(&kept, learned, LIMIT), Ok(3));
    repo.branch_at("learned", learned, &kept).unwrap();
    assert_eq!(repo.commits("learned").unwrap(), Some(3));
}

// ---- Levels ----

/// (level, objects) of every segment in the database.
fn levels(file: &Path) -> Vec<(i64, i64)> {
    let db = Connection::open(file).unwrap();
    let sql = "SELECT level,objects FROM knotrail_segment ORDER BY sequence";
    let mut stmt = db.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(Result::unwrap).collect()
}
#[test]
fn small_segments_are_joined_and_every_commit_stays() {
    let scratch = Scratch::new("levels");
    let file = scratch.file();
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    // Loaded before anything was joined, and never again.
    let early = repo.load(Verify::OnRead).unwrap();
    let nodes: Vec<_> = (1..=40).map(|id| put(id, 0)).collect();
    let mut tips = vec![];
    let commits = amount(700, 5000) as i64;
    for n in 0..commits {
        let change = [put(1 + n as u64 % 40, n)];
        let edits = if n == 0 { &nodes[..] } else { &change };
        let parent = tips.last().copied();
        let next = commit(&store, parent.as_slice(), edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tips.push(next.admit(&mut store).unwrap());
        let levels = levels(&file);
        let most = |level| levels.iter().filter(|row| row.0 == level).count();
        assert!((0..5).all(|level| most(level) < 16), "{levels:?}");
        // In base 16, as many of each level as the digit says.
        let digits = (0..5).map(|level| (n + 1) >> (4 * level) & 15);
        assert!(digits.eq((0..5).map(|level| most(level) as i64)));
    }
    let tip = tips[tips.len() - 1];
    let parts: i64 = ask(&file, "SELECT count(*) FROM knotrail_part");
    let needed = "SELECT sum((length+4031)/4032) FROM knotrail_segment";
    assert_eq!(parts, ask::<i64>(&file, needed), "parts that nobody needs");
    for store in [
        &early,
        &repo.load(Verify::Now).unwrap(),
        &repo.load(Verify::OnRead).unwrap(),
    ] {
        assert_eq!(verify_history(store, tip, LIMIT), Ok(tips.len()));
        repo.check_heads(store, LIMIT).unwrap();
    }
    // An object that two segments share is there once after joining.
    let pack = repo.compact(&store, &[], LIMIT).unwrap();
    assert!(levels(&file).is_empty());
    assert_eq!(ask::<i64>(&file, "SELECT count(*) FROM knotrail_part"), 0);
    assert_eq!(verify_history(&early, tip, LIMIT), Ok(tips.len()));
    assert_eq!(fs::metadata(&pack.path).unwrap().len(), pack.length);
}
/// Damage in a segment is refused when it would be joined, and nothing is lost.
#[test]
fn a_damaged_segment_is_not_joined() {
    let scratch = Scratch::new("damaged-join");
    let file = scratch.file();
    let mut store = Store::new();
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let nodes: Vec<_> = (1..=40).map(|id| put(id, 0)).collect();
    let mut tip = None;
    for n in 0..15 {
        let edits = if n == 0 {
            nodes.clone()
        } else {
            vec![put(n, 5)]
        };
        let next = commit(&store, tip.as_slice(), &edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = Some(next.admit(&mut store).unwrap());
    }
    let next = commit(&store, tip.as_slice(), &[put(20, 5)]).unwrap();
    drop(repo);
    let whole: Vec<u8> = ask(&file, "SELECT data FROM knotrail_part WHERE part=2");
    for at in (0..whole.len()).step_by(37) {
        let mut changed = whole.clone();
        changed[at] ^= 4;
        let db = Connection::open(&file).unwrap();
        let put = "UPDATE knotrail_part SET data=?1 WHERE part=2";
        db.execute(put, params![changed]).unwrap();
        let mut repo = quick(&file).unwrap();
        // Zeros between objects hold nothing and are written new.
        if repo.load(Verify::Now).is_err() && whole[at] != 0 {
            assert!(repo.publish(MAIN, &next, &[]).is_err(), "{at}");
        }
        if repo.head(MAIN).unwrap() == tip {
            assert_eq!(levels(&file).len(), 15);
        } else {
            return;
        }
    }
}
/// Trying again does not help, so this is no refusal that asks for it.
#[test]
fn a_damaged_segment_among_sixteen_is_told_from_a_head_that_moved() {
    let scratch = Scratch::new("told");
    let file = scratch.file();
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let (mut store, mut tip) = (Store::new(), None);
    for n in 0..15 {
        let next = commit(&store, tip.as_slice(), &[put(n + 1, 0)]).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = Some(next.admit(&mut store).unwrap());
    }
    let next = commit(&store, tip.as_slice(), &[put(20, 5)]).unwrap();
    let whole: Vec<u8> = ask(&file, "SELECT data FROM knotrail_part WHERE part=2");
    let db = Connection::open(&file).unwrap();
    let put_part = |bytes: &[u8]| {
        let sql = "UPDATE knotrail_part SET data=?1 WHERE part=2";
        db.execute(sql, params![bytes]).unwrap();
    };
    // In a digest of the directory, and in the last object.
    let last = whole.iter().rposition(|byte| *byte != 0).unwrap();
    for at in [40, last] {
        let mut changed = whole.clone();
        changed[at] ^= 1;
        put_part(&changed);
        for _ in 0..2 {
            let refused = repo.publish(MAIN, &next, &[]);
            assert!(
                matches!(refused, Err(Failure::Graph(Error::Damaged))),
                "{at}: {refused:?}"
            );
            assert_eq!(repo.head(MAIN).unwrap(), tip);
        }
        assert!(matches!(
            repo.load(Verify::Now),
            Err(Failure::Graph(Error::Damaged))
        ));
    }
    // Whoever still has everything can repair it, and so can a backup.
    repo.compact(&store, &[], LIMIT).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    check_all(&repo).unwrap();
}
#[test]
fn a_refused_write_leaves_no_pack() {
    let (sample, scratch) = published("refused");
    let mut repo = quick(&scratch.file()).unwrap();
    let packs = repo.packs().unwrap();
    repo.publish(MAIN, &sample.next, &[]).unwrap();
    // The branch has moved past its parent.
    let late = commit(&sample.store, &[sample.main.pin()], &[put(5, 9)]).unwrap();
    let refused = repo.publish_packed(MAIN, &late, &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
    assert!(repo.unreferenced().unwrap().is_empty());
    // One that is in use stays, although the same pack was written again.
    assert!(repo.publish_packed(MAIN, &sample.first, &[]).is_err());
    assert!(repo.unreferenced().unwrap().is_empty());
    assert_eq!(repo.packs().unwrap(), packs);
    check_all(&repo).unwrap();
}
/// What hides behind a damaged directory is not reported as absent.
#[test]
fn a_hidden_object_is_damage_and_not_missing() {
    let scratch = Scratch::new("hidden");
    let file = scratch.file();
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let nodes: Vec<_> = (1..=40).map(|id| put(id, 0)).collect();
    let first = commit(&Store::new(), &[], &nodes).unwrap();
    repo.publish(MAIN, &first, &[]).unwrap();
    let whole: Vec<u8> = ask(&file, "SELECT data FROM knotrail_part WHERE part=1");
    let at = whole
        .windows(32)
        .position(|pin| pin == first.pin())
        .unwrap();
    let mut changed = whole.clone();
    changed[at + 20] ^= 1;
    let db = Connection::open(&file).unwrap();
    db.execute("UPDATE knotrail_part SET data=?1", params![changed])
        .unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    assert_eq!(Graph::open(&store, first.pin()).err(), Some(Error::Damaged));
    // One that never was there is missing, if everything else is whole.
    db.execute("UPDATE knotrail_part SET data=?1", params![whole])
        .unwrap();
    assert_eq!(Graph::open(&store, [7; 32]).err(), Some(Error::Missing));
    assert!(Graph::open(&store, first.pin()).is_ok());
    // Nor is one that cannot be read. Something answers for it later.
    let next = commit(&store, &[first.pin()], &[put(1, 1)]).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    db.execute_batch("ALTER TABLE knotrail_part RENAME TO away")
        .unwrap();
    assert_eq!(Graph::open(&store, next.pin()).err(), Some(Error::Unread));
    db.execute_batch("ALTER TABLE away RENAME TO knotrail_part")
        .unwrap();
    assert!(Graph::open(&store, next.pin()).is_ok());
}

// ---- What SQLite finds in a file ----

#[test]
fn a_check_of_the_file_repeats_all_that_is_found() {
    const ROWS: usize = 300;
    let scratch = Scratch::new("many-findings");
    let db = Connection::open(scratch.file()).unwrap();
    // The table gets its rows while nobody knows of the index.
    let sql = format!(
        "CREATE TABLE t(a INTEGER);
         CREATE INDEX i ON t(a);
         CREATE TEMP TABLE kept AS SELECT * FROM main.sqlite_schema WHERE name='i';
         PRAGMA writable_schema=ON;
         DELETE FROM main.sqlite_schema WHERE name='i';
         PRAGMA writable_schema=RESET;
         WITH n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{ROWS})
             INSERT INTO t SELECT i FROM n;
         PRAGMA writable_schema=ON;
         INSERT INTO main.sqlite_schema SELECT * FROM temp.kept;
         PRAGMA writable_schema=RESET;"
    );
    db.execute_batch(&sql).unwrap();
    drop(db);
    let found = Repository::check_file(&scratch.file()).unwrap();
    let missing = found
        .iter()
        .filter(|line| line.contains("missing from index"));
    assert_eq!(missing.count(), ROWS);
}
/// SQLite says that with an error, and gives no line about it.
#[test]
fn a_file_too_broken_to_be_checked_is_a_finding() {
    const FIRST_TREE: usize = 100;
    let (_, scratch) = published("broken");
    let mut bytes = fs::read(scratch.file()).unwrap();
    bytes[FIRST_TREE] = 0xff;
    fs::write(scratch.file(), bytes).unwrap();
    let found = Repository::check_file(&scratch.file()).unwrap();
    assert!(!found.is_empty());
}
