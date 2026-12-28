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

use knotrail::{compute::*, ordered2::*, Pin};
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
/// Each entry of the session by a search of its own, and each row of the list.
fn evidence(file: &Path) -> Evidence {
    let db = Connection::open(file).unwrap();
    let mut entry = db
        .prepare("SELECT entry FROM knotrail_log WHERE session=1 AND number=?1")
        .unwrap();
    let mut row = db
        .prepare("SELECT content FROM knotrail_session WHERE id=?1 AND id>1")
        .unwrap();
    let mut all = Evidence::new();
    for n in 0..=i64::from(TICKS) {
        if let Ok(bytes) = entry.query_row([n], |r| r.get(0)) {
            all.insert(("entry".into(), n), bytes);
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
    publishes: bool,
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
    for turn in 0..SAVES {
        let graph = Graph::open(&now.store, tip).unwrap();
        let told = [(PROMPT, f64::from(turn) / 3.0), (WAITS, 1.0)];
        session.observe(&graph, told).unwrap();
        session.settle(&graph).unwrap();
        if is_anew {
            // Another repository knows nothing of the save before.
            now.repo = Repository::open(file, Durability::System).unwrap();
        }
        if let Err(why) = now.sessions.save(&mut now.repo, "main", &mut session) {
            refused = Some((turn, format!("{why:?}")));
            break;
        }
        if publishes {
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
/// first one, for each kind of page, and how often evidence was lost.
fn compare(publishes: bool) -> (BTreeMap<String, u32>, u32) {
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
        other.observe(&graph, [(PROMPT, 1.0)]).unwrap();
        sessions
            .save(&mut repo, &format!("other {n}"), &mut other)
            .unwrap();
    }
    // Then there are free pages.
    sessions.forget_results(&mut repo).unwrap();
    drop((session, sessions, repo));
    query(&file, "PRAGMA wal_checkpoint(TRUNCATE)", |_| Ok(()));
    let healthy = fs::read(&file).unwrap();
    let (was, slots) = (evidence(&file), free(&healthy));
    assert_eq!(was.len(), TICKS as usize + 1 + OTHERS);
    let mut targets = pages(&file, "knotrail_session");
    assert!(targets.len() > 2);
    targets.extend(pages(&file, "knotrail_log").into_iter().step_by(4));
    // Which free page each save takes. Damage is noticed by the save that takes it.
    let used = || -> BTreeSet<usize> {
        let all = query(&file, "SELECT pageno FROM dbstat", |r| r.get::<_, i64>(0));
        all.into_iter().map(|page| page as usize).collect()
    };
    let (mut before, mut taken) = (used(), vec![]);
    let healthy_run = go_on(&file, tip, &was, false, publishes, |turn| {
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
    let (mut early, mut lost, mut kinds) = (0, 0, BTreeMap::new());
    for (page, kind) in &targets {
        for (turn, slot) in slots {
            let mut bytes = healthy.clone();
            let name = u32::try_from(*page).unwrap().to_be_bytes();
            bytes[*slot..*slot + 4].copy_from_slice(&name);
            put_back(&file, &bytes);
            let first = go_on(&file, tip, &was, true, publishes, drop);
            put_back(&file, &bytes);
            let later = go_on(&file, tip, &was, false, publishes, drop);
            let place = format!("page {page} ({kind}) in the place of one taken at {turn}");
            assert_eq!(first.1, later.1, "{place}: {first:?} {later:?}");
            lost += u32::from(later.1);
            let turn = |said: &(Option<(u32, String)>, bool)| said.0.as_ref().map(|(n, _)| *n);
            assert_eq!(turn(&first), turn(&later), "{place}: {first:?} {later:?}");
            match turn(&later) {
                Some(0) => early += 1,
                Some(_) => {
                    *kinds.entry(kind.clone()).or_insert(0) += 1;
                }
                None => {}
            }
        }
    }
    println!("refused at the first save {early}, at a later one {kinds:?}, lost {lost}");
    (kinds, lost)
}
#[test]
fn a_save_that_goes_on_refuses_to_write_over_evidence_as_the_first_one_does() {
    let (kinds, lost) = compare(false);
    assert_eq!(lost, 0);
    // The later ones are those that only the pages show.
    assert!(
        kinds.len() > 1 && kinds.values().sum::<u32>() > 10,
        "{kinds:?}"
    );
}
/// What a publish wrote over is gone, and the next save has to say so.
#[test]
fn a_save_that_goes_on_notices_what_a_publish_wrote_over() {
    let (kinds, lost) = compare(true);
    assert!(lost > 0 && kinds.len() > 1, "{lost} {kinds:?}");
}
