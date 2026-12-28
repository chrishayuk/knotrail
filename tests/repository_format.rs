#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! What a repository says about itself, and what is refused because of it.
#[path = "stored/seal.rs"]
mod seal;
mod stored;

use knotrail::{ordered2::*, Error};
use rusqlite::{params, Connection};
use seal::change;
use std::{collections::BTreeSet, fs, io, path::Path};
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
