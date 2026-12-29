#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The list of free pages of a file is damaged and names a page that saved evidence stands
//! on. A save takes it, writes over it, and SQLite reports nothing.
//!
//! A repository that saves for the first time reads all evidence again and refuses such a
//! save. One that goes on saving reads only what it wrote, and has to refuse the same save.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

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

const PAGE: usize = 4096;
/// Where the file names the first page of its free list.
const FREE: usize = 32;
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
}
const PLAIN: How = How {
    publishes: false,
    saves: SAVES,
    ticks: 1,
    cache: None,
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
        let mut bytes = value.to_bits().to_le_bytes().to_vec();
        bytes.resize(1000, 7);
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
fn number(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}
/// Where each entry of the free list stands in the file.
fn free(bytes: &[u8]) -> Vec<usize> {
    let (mut trunk, mut all) = (number(bytes, FREE), vec![]);
    while trunk != 0 {
        let at = (trunk - 1) * PAGE;
        all.extend((0..number(bytes, at + 4)).map(|i| at + 8 + 4 * i));
        trunk = number(bytes, at);
    }
    all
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
/// Each entry of every session by a search of its own, and each row of the list.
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
/// that is opened anew for each save. Returns how many saves were refused later than the
/// first one, for each kind of page, and how often evidence was lost, first by the one that
/// is opened anew.
fn compare(how: How) -> (BTreeMap<String, u32>, (u32, u32)) {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    let tip = repo
        .publish("base", &first, &[])
        .map(|_| first.pin())
        .unwrap();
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
            let told = [(PROMPT, f64::from(tick) / 8.0)];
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
    query(&file, "PRAGMA wal_checkpoint(TRUNCATE)", |_| Ok(()));
    let healthy = fs::read(&file).unwrap();
    let (was, slots) = (evidence(&file), free(&healthy));
    assert_eq!(was.len(), 2 * TICKS as usize + 3 * OTHERS);
    let mut targets = pages(&file, "knotrail_session");
    assert!(targets.len() > 2);
    let step = if how.ticks > 1 { 16 } else { 4 };
    let (more, leaves): (Vec<_>, Vec<_>) = pages(&file, "knotrail_log")
        .into_iter()
        .partition(|(_, kind)| kind == "overflow");
    targets.extend(more.into_iter().step_by(step));
    targets.extend(leaves.into_iter().step_by(step / 4));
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
    let slots = [
        &taken[0],
        later[0],
        later[later.len() / 2],
        later[later.len() - 1],
    ];
    let (mut early, mut lost, mut kinds) = (0, (0, 0), BTreeMap::new());
    for (page, kind) in &targets {
        for (turn, slot) in slots {
            let mut bytes = healthy.clone();
            let name = u32::try_from(*page).unwrap().to_be_bytes();
            bytes[*slot..*slot + 4].copy_from_slice(&name);
            put_back(&file, &bytes);
            let first = go_on(&file, tip, &was, true, how, drop);
            put_back(&file, &bytes);
            let later = go_on(&file, tip, &was, false, how, drop);
            let place = format!("page {page} ({kind}) in the place of one taken at {turn}");
            let said = format!("{place}: {first:?} {later:?}");
            // One that is opened anew never reads the log of another session.
            assert!(first.1 || !later.1, "{said}");
            // Only what the first save of all wrote over is not known to it.
            assert!(how.publishes || !later.1 || *turn == 0, "{said}");
            lost.0 += u32::from(first.1);
            lost.1 += u32::from(later.1);
            let turn = |said: &(Option<(u32, String)>, bool)| said.0.as_ref().map(|(n, _)| *n);
            let when = |said| turn(said).unwrap_or(u32::MAX);
            assert!(when(&later) <= when(&first), "{said}");
            match turn(&later) {
                Some(0) => early += 1,
                Some(_) => {
                    *kinds.entry(kind.clone()).or_insert(0) += 1;
                }
                None => {}
            }
        }
    }
    println!("refused at the first save {early}, at a later one {kinds:?}, lost {lost:?}");
    (kinds, lost)
}
#[test]
fn a_save_that_goes_on_refuses_to_write_over_evidence_as_the_first_one_does() {
    let (kinds, lost) = compare(PLAIN);
    // One that is opened anew reads no log of another session, and so loses what stood there.
    // The first save of all has not seen any page either.
    assert!(lost.0 > lost.1 + 10, "{lost:?}");
    // The later ones are those that only the pages show.
    assert!(
        kinds.len() > 1 && kinds.values().sum::<u32>() > 10,
        "{kinds:?}"
    );
}
/// What a publish wrote over is gone, and the next save has to say so.
#[test]
fn a_save_that_goes_on_notices_what_a_publish_wrote_over() {
    let (kinds, lost) = compare(How {
        publishes: true,
        ..PLAIN
    });
    assert!(lost.1 > 0 && kinds.len() > 1, "{lost:?} {kinds:?}");
}
/// SQLite writes a page before the commit if it has no room for it, and again if it changes
/// later. Until the commit, no frame behind that one has the salts of its log.
#[test]
fn a_save_that_goes_on_notices_the_same_with_a_very_small_cache() {
    let (kinds, lost) = compare(How {
        cache: Some(4),
        ..PLAIN
    });
    assert!(lost.0 > lost.1 + 10, "{lost:?}");
    assert!(kinds.values().sum::<u32>() > 10, "{kinds:?}");
}
/// The same with the cache that everybody has, of 2 MB.
#[test]
fn a_save_that_goes_on_notices_the_same_if_it_is_larger_than_the_cache() {
    let (kinds, lost) = compare(How {
        saves: 3,
        ticks: 300,
        ..PLAIN
    });
    assert!(lost.0 >= lost.1, "{lost:?}");
    assert!(kinds.values().sum::<u32>() > 4, "{kinds:?}");
}
