#![cfg(all(feature = "compute", feature = "sqlite"))]
//! SQLite copies a damaged page and says nothing. If the page hides rows, the copy is sound
//! and lacks them. So a backup checks the original first, and refuses if that can concern
//! anything but results.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
mod stored;

use knotrail::{compute::*, ordered2::*};
use learning::{base, LIMITS};
use logged::{seen, Bits, Pupil, Seen, PROMPT, WAITS};
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use stored::{again, amount, check_all, quick, Scratch, LIMIT};

const NAMES: [&str; 2] = ["one", "other"];
const PAGE: usize = 4096;
/// Where a page has the number of its rows, and where those begin on one that has others
/// below it.
const CELLS: usize = 3;
const INNER: usize = 12;
/// What these hold can be made again.
const RESULTS: [&str; 4] = [
    "knotrail_placed",
    "knotrail_result",
    "knotrail_derived",
    "knotrail_dropped",
];

/// A repository with something in every table that a session or a branch writes.
fn filled(file: &Path) {
    let mut repo = Repository::create(file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let mut tip = first.pin();
    for i in 0..4 {
        let next = commit(&store, &[tip], &base(f64::from(i) + 1.0)).unwrap();
        repo.publish("base", &next, &[]).unwrap();
        repo.branch(&format!("kept{i}"), "base").unwrap();
        repo.add_notes(&[note(i)]).unwrap();
        tip = next.admit(&mut store).unwrap();
    }
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
    for name in NAMES {
        let graph = Graph::open(&store, first.pin()).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        for i in 0..12 {
            let seen = [(PROMPT, f64::from(i % 5) / 4.0), (WAITS, 1.0)];
            e.observe(&mut store, seen).unwrap();
        }
        e.settle(&store).unwrap();
        sessions.save_evolution(&mut repo, name, &mut e).unwrap();
        for _ in 0..2 {
            let checkpoint = e.checkpoint(&store, &Bits).unwrap();
            let saved = sessions.save_evolution_checkpoint(&mut repo, name, &mut e, &checkpoint);
            saved.unwrap();
            e.observe(&mut store, [(PROMPT, 0.5), (WAITS, 1.0)])
                .unwrap();
            e.settle(&store).unwrap();
            sessions.save_evolution(&mut repo, name, &mut e).unwrap();
        }
    }
    drop((repo, sessions));
    let db = Connection::open(file).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}
fn note(i: i32) -> Note {
    let (kind, data) = ("why".into(), i.to_le_bytes().to_vec());
    Note { kind, data }
}
/// Every table and index, the list of them included, and its first page.
fn trees(file: &Path) -> Vec<(String, usize)> {
    let db = Connection::open(file).unwrap();
    let all = "SELECT name,rootpage FROM sqlite_schema WHERE rootpage>0 ORDER BY name";
    let mut all = db.prepare(all).unwrap();
    let all = all.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)));
    let list = [("sqlite_schema".to_owned(), 1)];
    all.unwrap().map(Result::unwrap).chain(list).collect()
}
/// Where the page begins, which on the first one is behind the header of the file.
fn start(page: usize) -> usize {
    const FILE_HEADER: usize = 100;
    (page - 1) * PAGE + if page == 1 { FILE_HEADER } else { 0 }
}
fn cells(bytes: &[u8], page: usize) -> usize {
    let at = start(page) + CELLS;
    usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
}
/// This page and all below it.
fn pages(bytes: &[u8], page: usize, out: &mut Vec<usize>) {
    out.push(page);
    let at = start(page);
    if !matches!(bytes[at], 0x02 | 0x05) {
        return;
    }
    let child = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    for i in 0..cells(bytes, page) {
        let cell = at + INNER + 2 * i;
        let cell = usize::from(u16::from_be_bytes([bytes[cell], bytes[cell + 1]]));
        pages(bytes, child((page - 1) * PAGE + cell), out);
    }
    pages(bytes, child(at + 8), out);
}
/// The names of all trees that have rows, each with the ways to hide some of them.
fn damages(file: &Path) -> BTreeMap<String, Vec<Vec<u8>>> {
    let whole = fs::read(file).unwrap();
    let mut out = BTreeMap::new();
    for (name, root) in trees(file) {
        let mut all = vec![];
        pages(&whole, root, &mut all);
        for page in all {
            let is = cells(&whole, page);
            let fewer: BTreeSet<usize> = (is > 0)
                .then(|| [0, is / 2, is - 1])
                .into_iter()
                .flatten()
                .collect();
            for fewer in fewer {
                let mut bytes = whole.clone();
                let at = start(page) + CELLS;
                bytes[at..at + 2].copy_from_slice(&(fewer as u16).to_be_bytes());
                out.entry(name.clone()).or_insert_with(Vec::new).push(bytes);
            }
        }
    }
    out
}
fn files(dir: &Path) -> BTreeSet<String> {
    let all = fs::read_dir(dir).unwrap();
    let names = all.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.collect()
}
/// Rows of every table, but not who the file is.
fn rows(file: &Path) -> BTreeMap<String, Vec<String>> {
    let db = Connection::open(file).unwrap();
    let mut out = BTreeMap::new();
    for (table, _) in trees(file) {
        let is_table = table.starts_with("knotrail_") && table != "knotrail_meta";
        let Ok(mut all) = db.prepare(&format!("SELECT * FROM \"{table}\"")) else {
            continue;
        };
        if !is_table {
            continue;
        }
        let width = all.column_count();
        let row = |r: &rusqlite::Row<'_>| {
            let columns = (0..width).map(|i| format!("{:?}", r.get_ref(i).unwrap()));
            Ok(columns.collect::<Vec<_>>().join("|"))
        };
        let all = all.query_map([], row).unwrap().map(Result::unwrap);
        out.insert(table, all.collect());
    }
    out
}
/// Every evolution as it is once everything is settled.
fn told(file: &Path) -> Vec<Seen> {
    let mut repo = quick(file).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
    let told = NAMES.map(|name| {
        let e = sessions.open_evolution(&repo, name, Pupil::default(), &mut store, LIMITS);
        let mut e = e.unwrap().unwrap();
        e.settle(&store).unwrap();
        seen(e.session())
    });
    told.into()
}
/// The repository there refuses a backup by name and leaves nothing of one.
fn refuses(dir: &Scratch, at: &str) -> Failure {
    let bytes = fs::read(dir.file()).unwrap();
    let repo = quick(&dir.file()).unwrap();
    let before = files(&dir.0);
    let refused = repo.backup(&dir.0.join("copy")).map(drop).unwrap_err();
    let is_named = matches!(refused, Failure::File(_) | Failure::Damaged(_));
    assert!(is_named, "{at}: {refused:?}");
    assert_eq!(files(&dir.0), before, "{at}");
    drop(repo);
    assert_eq!(fs::read(dir.file()).unwrap(), bytes, "{at}");
    refused
}
/// Every page of every table and index loses count of some of its rows. The evidence is
/// copied whole, or there is no copy.
#[test]
fn a_page_that_hides_evidence_is_never_copied() {
    let scratch = Scratch::new("hidden");
    let whole = scratch.0.join("whole");
    filled(&whole);
    let good = scratch.0.join("good");
    drop(quick(&whole).unwrap().backup(&good).unwrap());
    let (there, right) = (rows(&whole), told(&good));
    assert_eq!(rows(&good), there);

    let (mut refused, mut copied) = (BTreeSet::new(), BTreeSet::new());
    let mut without = 0;
    let damages = damages(&whole);
    for (tree, damages) in &damages {
        let is_result = tree == "sqlite_sequence" || RESULTS.iter().any(|t| tree.contains(t));
        for (number, bytes) in damages.iter().enumerate() {
            let at = format!("{tree} {number}");
            let dir = Scratch::new("hidden-one");
            fs::write(dir.file(), bytes).unwrap();
            let Ok(repo) = quick(&dir.file()) else {
                assert!(!is_result, "{at}");
                continue;
            };
            if !is_result && !tree.starts_with("sqlite_autoindex") {
                drop(repo);
                refuses(&dir, &at);
                refused.insert(tree.as_str());
                continue;
            }
            let to = dir.0.join("copy");
            let copy = repo.backup(&to);
            drop(copy.unwrap_or_else(|e| panic!("{at}: {e:?}")));
            drop(repo);
            assert_eq!(fs::read(dir.file()).unwrap(), *bytes, "{at}");
            let now = rows(&to);
            for (table, rows) in &there {
                if !RESULTS.contains(&table.as_str()) {
                    assert_eq!(now[table], *rows, "{at}: {table}");
                }
            }
            if !is_result {
                // It was made again from the table.
                assert_eq!(now, there, "{at}");
                assert!(Repository::check_file(&to).unwrap().is_empty(), "{at}");
            }
            without += usize::from(RESULTS.iter().all(|table| now[*table].is_empty()));
            assert!(told(&to) == right, "{at}: another answer");
            copied.insert(tree.as_str());
        }
    }
    for table in ["log", "tick", "checkpoint", "doubt", "segment", "note"] {
        assert!(refused.contains(format!("knotrail_{table}").as_str()));
    }
    for tree in RESULTS {
        assert!(copied.contains(tree), "{tree}");
    }
    assert!(copied.contains("sqlite_autoindex_knotrail_checkpoint_1"));
    assert!(without > 0, "SQLite could read every damaged page");
}
/// Whose such a page is, nobody can say. So it counts as evidence, though the rows of the
/// evidence are all there now.
#[test]
fn what_belongs_to_no_single_table_refuses_a_backup() {
    let scratch = Scratch::new("shared");
    filled(&scratch.file());
    let whole = fs::read(scratch.file()).unwrap();
    let roots: BTreeMap<String, usize> = trees(&scratch.file()).into_iter().collect();
    // The last page of the results is one of another table, which SQLite looks at before or
    // after them. It names only the later of the two.
    let at = start(roots["knotrail_placed"]) + 8;
    assert!(matches!(
        whole[start(roots["knotrail_placed"])],
        0x02 | 0x05
    ));
    let evidence = [
        "log",
        "tick",
        "doubt",
        "head",
        "note",
        "session",
        "checkpoint",
    ];
    let mut all = vec![];
    for table in evidence {
        let mut twice = whole.clone();
        let page = roots[&format!("knotrail_{table}")] as u32;
        twice[at..at + 4].copy_from_slice(&page.to_be_bytes());
        all.push((table, twice));
    }
    // The header says that there is one free page more.
    const FREE: usize = 36;
    let mut free = whole.clone();
    free[FREE + 3] += 1;
    all.push(("free", free));
    for (what, bytes) in all {
        fs::write(scratch.file(), &bytes).unwrap();
        let refused = refuses(&scratch, what);
        assert!(matches!(refused, Failure::File(_)), "{what}: {refused:?}");
    }
}
/// Each session goes on, and another branch and note are there.
fn more(file: &Path) {
    let mut repo = quick(file).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
    for name in NAMES {
        let e = sessions.open_evolution(&repo, name, Pupil::default(), &mut store, LIMITS);
        let mut e = e.unwrap().unwrap();
        for _ in 0..2 {
            let checkpoint = e.checkpoint(&store, &Bits).unwrap();
            let saved = sessions.save_evolution_checkpoint(&mut repo, name, &mut e, &checkpoint);
            saved.unwrap();
            e.observe(&mut store, [(PROMPT, 0.25), (WAITS, 1.0)])
                .unwrap();
            e.settle(&store).unwrap();
            sessions.save_evolution(&mut repo, name, &mut e).unwrap();
        }
    }
    repo.add_notes(&[note(77)]).unwrap();
    repo.branch("later", "base").unwrap();
    drop((repo, sessions, store));
    let db = Connection::open(file).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}
/// The disk lost a write, so one page is an older one, which is whole. **Rows of a table are
/// gone then, and maybe only an index tells.** An index that has more than its table is no
/// index that is wrong.
#[test]
fn a_page_from_before_takes_no_evidence_along() {
    let scratch = Scratch::new("before");
    let file = scratch.file();
    filled(&file);
    let old = fs::read(&file).unwrap();
    more(&file);
    let new = fs::read(&file).unwrap();
    let (there, right) = (rows(&file), told(&file));
    // That opened it, and left the bytes alone.
    fs::write(&file, &new).unwrap();
    let mut owner = BTreeMap::new();
    for (name, root) in trees(&file) {
        let mut all = vec![];
        pages(&new, root, &mut all);
        owner.extend(all.into_iter().map(|page| (page, name.clone())));
    }

    let (mut refused, mut copied, mut unseen) = (BTreeSet::new(), 0, BTreeSet::new());
    // Alone, and beside a page of results that hides rows.
    let also = damages(&file)["knotrail_result"].last().unwrap().clone();
    for (is_alone, new) in [(true, &new), (false, &also)] {
        for page in 1..=old.len() / PAGE {
            let range = (page - 1) * PAGE..page * PAGE;
            if old[range.clone()] == new[range.clone()] {
                continue;
            }
            let who = owner.get(&page).cloned().unwrap_or_default();
            let at = format!("{who} at {page}, alone {is_alone}");
            let mut bytes = new.clone();
            bytes[range.clone()].copy_from_slice(&old[range]);
            let dir = Scratch::new("before-one");
            fs::write(dir.file(), &bytes).unwrap();
            let Ok(repo) = quick(&dir.file()) else {
                continue;
            };
            let to = dir.0.join("copy");
            let Ok(copy) = repo.backup(&to) else {
                drop(repo);
                refuses(&dir, &at);
                refused.insert(who);
                continue;
            };
            drop((repo, copy));
            let now = rows(&to);
            let evidence = there.iter().filter(|(t, _)| !RESULTS.contains(&t.as_str()));
            let mut lost = evidence.filter(|(table, rows)| now[*table] != **rows);
            if let Some((table, _)) = lost.next() {
                if table == "knotrail_doubt" {
                    // Neither SQLite nor the audit sees that. The logs say it again.
                    assert!(told(&to) == right, "{at}: another answer");
                } else {
                    // SQLite sees nothing there, and an audit does, also in the copy.
                    assert!(is_alone, "{at}: {table}");
                    let seen = Repository::check_file(&dir.file()).unwrap();
                    assert!(seen.is_empty(), "{at}: {table}, {seen:?}");
                    assert!(Repository::check_sessions(&to).is_err(), "{at}: {table}");
                }
                unseen.insert(who);
                continue;
            }
            copied += 1;
            assert!(told(&to) == right, "{at}: another answer");
        }
    }
    assert!(refused.contains("knotrail_checkpoint"), "{refused:?}");
    assert!(copied > 0);
    println!("refused {refused:?}, copied {copied}, not seen by SQLite {unseen:?}");
}
/// What it says is what helps: the file itself can still be copied, and the repository that
/// met the damage writes no more.
#[test]
fn a_refused_backup_says_how_to_keep_the_file() {
    let scratch = Scratch::new("told");
    filled(&scratch.file());
    let bytes = damages(&scratch.file())["knotrail_log"]
        .last()
        .unwrap()
        .clone();
    fs::write(scratch.file(), &bytes).unwrap();
    let mut repo = quick(&scratch.file()).unwrap();
    let refused = repo
        .backup(&scratch.0.join("copy"))
        .unwrap_err()
        .to_string();
    for part in ["copy the file itself", "Repository::recover"] {
        assert!(refused.contains(part), "{refused}");
    }
    let next = repo.add_notes(&[note(9)]);
    assert!(matches!(next, Err(Failure::File(_))), "{next:?}");
}

const PATIENCE: Duration = Duration::from_secs(60);
#[test]
fn a_process_that_publishes_until_it_is_told() {
    let Some(told) = stored::told() else { return };
    let [file, begun, stop] = [0, 1, 2].map(|n| Path::new(&told[n]));
    let mut repo = quick(file).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let mut tip = repo.head("base").unwrap().unwrap();
    let start = Instant::now();
    for i in 0.. {
        if stop.exists() || start.elapsed() > PATIENCE {
            return;
        }
        let next = commit(&store, &[tip], &base(f64::from(i % 7) + 9.0)).unwrap();
        repo.publish("base", &next, &[note(100 + i)]).unwrap();
        tip = next.admit(&mut store).unwrap();
        fs::write(begun, []).unwrap();
    }
}
#[test]
fn a_healthy_file_is_copied_while_another_process_writes() {
    let scratch = Scratch::new("beside");
    let file = scratch.file();
    filled(&file);
    let [begun, stop] = ["begun", "stop"].map(|name| scratch.0.join(name));
    let tell = [&file, &begun, &stop].map(|path| path.to_str().unwrap().to_owned());
    let tell = tell.each_ref().map(String::as_str);
    let mut writer = again("a_process_that_publishes_until_it_is_told", &tell)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !begun.exists() {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    let repo = quick(&file).unwrap();
    let mut seen = BTreeSet::new();
    for i in 0..amount(12, 100) {
        let to = scratch.0.join(format!("copy{i}"));
        let copy = repo.backup(&to).unwrap();
        check_all(&copy).unwrap();
        // The commit and its note are of one moment.
        let notes = copy.notes("why").unwrap().len();
        let base = copy.head("base").unwrap().unwrap();
        let store = copy.load(Verify::Now).unwrap();
        let checked = verify_history(&store, base, LIMIT).unwrap();
        assert_eq!(checked, notes + 1);
        drop(copy);
        assert!(Repository::check_file(&to).unwrap().is_empty());
        Repository::check_sessions(&to).unwrap();
        seen.insert(notes);
    }
    fs::write(&stop, []).unwrap();
    assert!(writer.wait().unwrap().success());
    assert!(seen.len() > 1, "nothing was written meanwhile");
}
