#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The list of free pages of a file is damaged and names a page that saved evidence stands
//! on. A save takes it, writes over it, and SQLite reports nothing.
//!
//! A repository that saves for the first time reads all evidence again and refuses such a
//! save. One that goes on saving reads only what it wrote, and has to refuse the same save.
#[path = "saved/free.rs"]
#[allow(dead_code)]
mod free;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use free::{free, number, PAGE};
use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    Pin,
};
use learning::{base, LIMITS};
use logged::{Pupil, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
};

const ROOM: u64 = 1 << 24;
const TICKS: u32 = 40;
const SAVES: u32 = 10;
/// How the saves behind the damage are made.
#[derive(Clone, Copy)]
struct How {
    publishes: bool,
    saves: u32,
    /// Ticks for each save, from the second one on.
    ticks: u32,
    /// Pages that SQLite keeps in memory. It writes the others before the commit, and one
    /// that is needed again then a second time.
    cache: Option<u32>,
    /// Whether the same is saved by one that is opened anew each time.
    is_compared: bool,
    /// Whether it lacks the tables that v0.9.0 does not make.
    is_old: bool,
}
const PLAIN: How = How {
    publishes: false,
    saves: SAVES,
    ticks: 1,
    cache: None,
    is_compared: true,
    is_old: false,
};
/// So many that the list of sessions takes several pages.
const OTHERS: usize = 60;

/// Values that take 1,000 bytes, so that entries go on in other pages.
struct Wide;
impl Codec for Wide {
    type Value = f64;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        // No two pages may say the same, or nobody sees that one was written over.
        let mut one = value.to_bits();
        let mut bytes = vec![];
        for n in 0..125 {
            bytes.extend(one.to_le_bytes());
            one = (one ^ n).wrapping_mul(6_364_136_223_846_793_005) ^ (one >> 29);
        }
        bytes
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        let bits = bytes.get(..8)?.try_into().ok()?;
        Some(f64::from_bits(u64::from_le_bytes(bits)))
    }
}
struct Open {
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Wide>>,
}
fn open(file: &Path) -> Open {
    let mut repo = Repository::open(file, Durability::System).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Wide, ROOM).unwrap());
    let store = repo.load(Verify::Now).unwrap();
    Open {
        repo,
        store,
        sessions,
    }
}
fn query<T>(file: &Path, sql: &str, read: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>) -> Vec<T> {
    let db = Connection::open(file).unwrap();
    let mut rows = db.prepare(sql).unwrap();
    let rows = rows.query_map([], read).unwrap();
    rows.filter_map(Result::ok).collect()
}
fn pages(file: &Path, table: &str) -> Vec<(usize, String)> {
    let sql = format!("SELECT pageno,pagetype FROM dbstat WHERE name='{table}'");
    query(file, &sql, |r| {
        Ok((r.get::<_, i64>(0)? as usize, r.get(1)?))
    })
}
type Evidence = BTreeMap<(String, i64), Vec<u8>>;
/// What nobody can compute again and no save here changes, with what names a row.
const KEPT: [&str; 7] = [
    "knotrail_head WHERE branch NOT LIKE 'beside%'",
    "knotrail_note",
    "knotrail_segment",
    "knotrail_part",
    "knotrail_feature",
    "knotrail_checkpoint",
    "knotrail_tick WHERE session>1",
];
/// Each entry of every session by a search of its own, each row of the list, and what else
/// is kept.
fn evidence(file: &Path) -> Evidence {
    let db = Connection::open(file).unwrap();
    let mut entry = db
        .prepare("SELECT entry FROM knotrail_log WHERE session=?1 AND number=?2")
        .unwrap();
    let mut row = db
        .prepare("SELECT content FROM knotrail_session WHERE id=?1 AND id>1")
        .unwrap();
    let mut all = Evidence::new();
    for session in 1..=OTHERS as i64 + 1 {
        let last = if session <= 2 { i64::from(TICKS) } else { 1 };
        for n in 0..=last {
            if let Ok(bytes) = entry.query_row([session, n], |r| r.get(0)) {
                all.insert((format!("entry of {session}"), n), bytes);
            }
        }
    }
    for n in 2..=OTHERS as i64 + 1 {
        if let Ok(bytes) = row.query_row([n], |r| r.get(0)) {
            all.insert(("row".into(), n), bytes);
        }
    }
    for table in KEPT {
        let mut find = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = find.column_count();
        let mut rows = find.query([]).unwrap();
        // It ends where the file cannot be read.
        while let Ok(Some(r)) = rows.next() {
            let value = |i| format!("{:?}", r.get_ref(i));
            let row: Vec<String> = (0..columns).map(value).collect();
            let key = format!("{table} {} {}", row[0], row[1]);
            all.insert((key, 0), row.concat().into_bytes());
        }
    }
    all
}
fn put_back(file: &Path, bytes: &[u8]) {
    for beside in ["-wal", "-shm"] {
        _ = fs::remove_file(format!("{}{beside}", file.display()));
    }
    fs::write(file, bytes).unwrap();
}
/// Save tick after tick until one is refused. Returns which, and whether any evidence of
/// before is lost then.
fn go_on(
    file: &Path,
    tip: Pin,
    was: &Evidence,
    is_anew: bool,
    how: How,
    mut saved: impl FnMut(u32),
) -> (Option<(u32, String)>, bool) {
    let mut now = open(file);
    let pupil = Pupil::default();
    let mut session = now
        .sessions
        .open(&now.repo, "main", pupil, &now.store, LIMITS)
        .unwrap()
        .unwrap();
    let mut refused = None;
    for turn in 0..how.saves {
        let graph = Graph::open(&now.store, tip).unwrap();
        for tick in 0..if turn == 0 { 1 } else { how.ticks } {
            let told = [(PROMPT, f64::from(1000 * turn + tick) / 3.0), (WAITS, 1.0)];
            session.observe(&graph, told).unwrap();
            session.settle(&graph).unwrap();
        }
        if is_anew {
            // Another repository knows nothing of the save before.
            now.repo = Repository::open(file, Durability::System).unwrap();
        }
        if let Err(why) = now.sessions.save(&mut now.repo, "main", &mut session) {
            refused = Some((turn, format!("{why:?}")));
            // The next one can take other pages, and must not go through for that.
            let next = now.sessions.save(&mut now.repo, "main", &mut session);
            assert!(
                matches!(next, Err(Failed::File(_))),
                "{why:?}, then {next:?}"
            );
            now.repo.load(Verify::OnRead).unwrap();
            break;
        }
        if how.publishes {
            // This takes free pages too, and nobody looks what stood there.
            let beside = commit(&Store::new(), &[], &base(f64::from(turn) + 0.5)).unwrap();
            let to = format!("beside {turn}");
            if let Err(why) = now.repo.publish(&to, &beside, &[]) {
                refused = Some((turn, format!("{why:?}")));
                // A list of the repository that is not whole refuses only what needs it, as
                // in v0.9.0. Whatever the sessions do then, nothing may be lost.
                let is_list = matches!(why, Failure::Damaged(_));
                for tick in 0..5 {
                    let told = [(PROMPT, f64::from(tick) / 7.0), (WAITS, 1.0)];
                    session.observe(&graph, told).unwrap();
                    session.settle(&graph).unwrap();
                    let next = now.sessions.save(&mut now.repo, "main", &mut session);
                    assert!(is_anew || is_list || next.is_err(), "{why:?}, {next:?}");
                }
                break;
            }
        }
        saved(turn);
    }
    drop((session, now));
    let is = evidence(file);
    (
        refused,
        was.iter()
            .any(|(place, bytes)| is.get(place) != Some(bytes)),
    )
}
/// Damage the free list in many ways, and compare a repository that goes on saving with one
/// that is opened anew for each save. Neither may lose anything. Returns how many saves were
/// refused later than the first one, for each kind of page.
fn compare(how: How) -> BTreeMap<String, u32> {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    let tip = repo
        .publish("base", &first, &[])
        .map(|_| first.pin())
        .unwrap();
    for n in 0..4 {
        let more = commit(&Store::new(), &[], &base(f64::from(n) + 0.25)).unwrap();
        let note = Note {
            kind: format!("kind {n}"),
            data: Wide.encode(&f64::from(n)),
        };
        repo.publish(&format!("more {n}"), &more, &[note]).unwrap();
    }
    let store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Wide, ROOM).unwrap());
    let mut session = Session::new(Pupil::default(), &graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        let told = [(PROMPT, f64::from(tick) / 8.0), (WAITS, 1.0)];
        session.observe(&graph, told).unwrap();
        session.settle(&graph).unwrap();
        sessions.save(&mut repo, "main", &mut session).unwrap();
    }
    for n in 0..OTHERS {
        let mut other = Session::new(Pupil::default(), &graph, LIMITS).unwrap();
        // The first of them has a long log too, with pages that only its own entries are on.
        for tick in 0..if n == 0 { TICKS } else { 1 } {
            // Nor may two sessions have learned the same.
            let told = [(PROMPT, f64::from(tick) / 8.0 + 1000.0 * (n + 1) as f64)];
            other.observe(&graph, told).unwrap();
        }
        sessions
            .save(&mut repo, &format!("other {n}"), &mut other)
            .unwrap();
    }
    // Then there are free pages.
    sessions.forget_results(&mut repo).unwrap();
    drop((session, sessions, repo));
    if let Some(pages) = how.cache {
        // This stays in the file.
        let db = Connection::open(&file).unwrap();
        db.execute_batch(&format!("PRAGMA default_cache_size={pages}"))
            .unwrap();
    }
    if how.is_old {
        let tables = "DROP TABLE knotrail_dropped; DROP TABLE knotrail_doubt";
        let db = Connection::open(&file).unwrap();
        db.execute_batch(tables).unwrap();
    }
    query(&file, "PRAGMA wal_checkpoint(TRUNCATE)", |_| Ok(()));
    let healthy = fs::read(&file).unwrap();
    let (was, slots) = (evidence(&file), free(&healthy));
    let named = |one: &str| was.keys().filter(|(key, _)| key.starts_with(one)).count();
    assert_eq!(
        named("entry") + named("row"),
        2 * TICKS as usize + 3 * OTHERS
    );
    for table in &KEPT[..KEPT.len() - 2] {
        assert!(named(table) > 0, "{table}");
    }
    let mut targets = pages(&file, "knotrail_session");
    assert!(targets.len() > 2);
    let step = if how.is_compared { 4 } else { 16 };
    let (more, leaves): (Vec<_>, Vec<_>) = pages(&file, "knotrail_log")
        .into_iter()
        .partition(|(_, kind)| kind == "overflow");
    targets.extend(more.into_iter().step_by(step));
    targets.extend(leaves.into_iter().step_by(step / 4));
    // Every page that another table or its index takes.
    let trees = "SELECT name FROM sqlite_schema WHERE rootpage>0 AND tbl_name IN
        ('knotrail_head','knotrail_note','knotrail_segment','knotrail_part','knotrail_feature')";
    let trees = query(&file, trees, |r| r.get::<_, String>(0));
    for tree in &trees {
        let of = pages(&file, tree).into_iter();
        targets.extend(of.map(|(page, _)| (page, tree.clone())));
    }
    if how.is_old {
        // All of the first save's pages are tried with each of these.
        targets = targets.into_iter().step_by(11).collect();
    }
    // Which free page each save takes. Damage is noticed by the save that takes it.
    let used = || -> BTreeSet<usize> {
        let all = query(&file, "SELECT pageno FROM dbstat", |r| r.get::<_, i64>(0));
        all.into_iter().map(|page| page as usize).collect()
    };
    let (mut before, mut taken) = (used(), vec![]);
    let healthy_run = go_on(&file, tip, &was, false, how, |turn| {
        let now = used();
        for slot in &slots {
            let page = number(&healthy, *slot);
            if now.contains(&page) && !before.contains(&page) {
                taken.push((turn, *slot));
            }
        }
        before = now;
    });
    assert_eq!(healthy_run, (None, false));
    let later: Vec<_> = taken.iter().filter(|(turn, _)| *turn > 0).collect();
    assert!(later.len() > 1, "{taken:?}");
    let slots = match how.is_old {
        // Some of these are for the new tables.
        true => taken.iter().filter(|(turn, _)| *turn == 0).collect(),
        false => vec![
            &taken[0],
            later[0],
            later[later.len() / 2],
            later[later.len() - 1],
        ],
    };
    let (mut early, mut kinds) = (0, BTreeMap::new());
    for (page, kind) in &targets {
        for (turn, slot) in &slots {
            let mut bytes = healthy.clone();
            let name = u32::try_from(*page).unwrap().to_be_bytes();
            bytes[*slot..*slot + 4].copy_from_slice(&name);
            let first = how.is_compared.then(|| {
                put_back(&file, &bytes);
                go_on(&file, tip, &was, true, how, drop)
            });
            put_back(&file, &bytes);
            let later = go_on(&file, tip, &was, false, how, drop);
            let place = format!("page {page} ({kind}) in the place of one taken at {turn}");
            let said = format!("{place}: {first:?} {later:?}");
            assert!(!later.1, "{said}");
            let turn = |said: &(Option<(u32, String)>, bool)| said.0.as_ref().map(|(n, _)| *n);
            let when = |said| turn(said).unwrap_or(u32::MAX);
            if let Some(first) = &first {
                assert!(!first.1 && when(&later) <= when(first), "{said}");
            }
            match turn(&later) {
                Some(0) => early += 1,
                Some(_) => {
                    *kinds.entry(kind.clone()).or_insert(0) += 1;
                }
                None => {}
            }
        }
    }
    println!("refused at the first save {early}, at a later one {kinds:?}");
    kinds
}
#[test]
fn a_save_that_goes_on_refuses_to_write_over_evidence_as_the_first_one_does() {
    let kinds = compare(PLAIN);
    // The later ones are those that only the pages show.
    assert!(
        kinds.len() > 1 && kinds.values().sum::<u32>() > 10,
        "{kinds:?}"
    );
}
/// The first save here makes tables that v0.9.0 would not, on pages that v0.9.0 would not take.
#[test]
fn the_first_save_to_a_file_of_before_writes_over_nothing_with_its_new_tables() {
    let kinds = compare(How {
        saves: 3,
        is_compared: false,
        is_old: true,
        ..PLAIN
    });
    // The first save has to notice, since only that one makes them.
    assert_eq!(kinds, BTreeMap::new());
}
/// A publish has to refuse the same.
#[test]
fn a_repository_that_goes_on_refuses_what_a_publish_would_write_over() {
    let kinds = compare(How {
        publishes: true,
        is_compared: false,
        ..PLAIN
    });
    assert!(kinds.values().sum::<u32>() > 10, "{kinds:?}");
}
/// A publish meets a page that is broken, which SQLite says. The next one would not meet it, and
/// can take other pages that are damaged too, so it is refused as well.
#[test]
fn a_broken_page_that_a_publish_meets_ends_all_writes() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let made = |n: u8| commit(&Store::new(), &[], &base(f64::from(n))).unwrap();
    let note = |n: u8| Note {
        kind: format!("kind {n}"),
        data: vec![n; 100],
    };
    repo.publish("one", &made(1), &[note(1)]).unwrap();
    drop(repo);
    let page = pages(&file, "knotrail_note")[0].0;
    let mut bytes = fs::read(&file).unwrap();
    // No page has this kind.
    bytes[(page - 1) * PAGE] = 0xFF;
    put_back(&file, &bytes);
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let met = repo.publish("two", &made(2), &[note(2)]);
    assert!(met.is_err());
    let next = repo.publish("three", &made(3), &[]);
    assert!(matches!(next, Err(Failure::File(_))), "{met:?}, {next:?}");
    // What is there can still be read.
    assert!(repo.head("one").unwrap().is_some());
    assert_eq!(repo.head("three").unwrap(), None);
}
/// SQLite writes a page before the commit if it has no room for it, and again if it changes
/// later. Until the commit, no frame behind that one has the salts of its log.
#[test]
fn a_save_that_goes_on_notices_the_same_with_a_very_small_cache() {
    let kinds = compare(How {
        cache: Some(4),
        is_compared: false,
        ..PLAIN
    });
    assert!(kinds.values().sum::<u32>() > 10, "{kinds:?}");
}
/// The same with the cache that everybody has, of 2 MB.
#[test]
fn a_save_that_goes_on_notices_the_same_if_it_is_larger_than_the_cache() {
    let kinds = compare(How {
        saves: 3,
        ticks: 300,
        is_compared: false,
        ..PLAIN
    });
    assert!(kinds.values().sum::<u32>() > 4, "{kinds:?}");
}
