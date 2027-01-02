//! A save that meets damaged results begins once more, and somebody else writes between.
use super::{
    meanwhile::{Bytes, Given},
    Sessions,
};
use crate::{
    compute::{log::tables::Failed, tables, Evaluation, Options, Session},
    ordered2::{commit, Body, Durability, Edit, Failure, Graph, Repository, Store, Verify},
    Error, Pin,
};
use rusqlite::{types::Value, Connection};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
};

/// When a test is asked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Moment {
    /// The first attempt is rolled back, and the second has not begun.
    Between,
    /// The second has written everything and is not committed.
    Written,
    /// A save is committed, and the lookups have not heard of it.
    Committed,
}
pub(super) type During = Box<dyn FnMut(Moment) + Send>;

impl<C> Sessions<C> {
    pub(super) fn meet(&self, moment: Moment, is_anew: bool) {
        let mut during = super::lock(&self.during);
        if let Some(during) = during.as_mut().filter(|_| is_anew) {
            during(moment);
        }
    }
}

const NAMES: [&str; 2] = ["mine", "theirs"];
const NODES: u64 = 3;
const PAGE: usize = 4096;
const ROOMY: u64 = 1 << 20;
const DERIVED: [&str; 3] = ["knotrail_placed", "knotrail_result", "knotrail_derived"];
/// Tells a copy of this test which file to die in.
const FILE: &str = "KNOTRAIL_TEST_AGAIN_FILE";
const COPY: &str = "compute::sessions::again::a_copy_dies_in_its_second_attempt";

struct Place(PathBuf);
impl Place {
    fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
fn put(id: u64) -> Edit {
    Edit::PutNode(id, Body::new("Given", id, &[]).unwrap())
}
fn shelf(file: &Path) -> (Repository, Arc<Sessions<Bytes>>) {
    let mut repo = Repository::open(file, Durability::System).unwrap();
    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
    (repo, Arc::new(sessions))
}
fn open(repo: &Repository, sessions: &Arc<Sessions<Bytes>>, name: &str) -> (Session<Given>, Pin) {
    let store = repo.load(Verify::Now).unwrap();
    let options = Options {
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let session = sessions.open(repo, name, Given, &store, options);
    let session = session.unwrap().unwrap();
    let tip = session.revision();
    (session, tip)
}
/// Correct the first tick, which has to end rows that were saved.
fn correct(repo: &Repository, (session, tip): &mut (Session<Given>, Pin), value: u64) {
    let store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, *tip).unwrap();
    for node in 1..=NODES {
        session.intervene(&graph, 0, node, Some(value)).unwrap();
    }
}
fn values(file: &Path, name: &str) -> Vec<Option<u64>> {
    let (repo, sessions) = shelf(file);
    let (mut session, tip) = open(&repo, &sessions, name);
    let store = repo.load(Verify::Now).unwrap();
    session.settle(&Graph::open(&store, tip).unwrap()).unwrap();
    let places = (0..session.ticks()).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    places
        .map(|(tick, id)| session.value(tick, id).copied())
        .collect()
}
fn audit(file: &Path, name: &str) -> Result<(), Failed> {
    let (repo, _) = shelf(file);
    let mut db = Connection::open(file).unwrap();
    let tx = db.transaction().unwrap();
    tables::audit(&tx, &repo.lineage(), name).map(drop)
}
fn is_clean(file: &Path) {
    for name in NAMES {
        audit(file, name).unwrap();
    }
}
/// All that the tables hold, read without an index.
fn content(file: &Path, tables: &[&str]) -> Vec<Vec<Value>> {
    let db = Connection::open(file).unwrap();
    let mut all = vec![];
    for table in tables {
        let sql = format!("SELECT * FROM {table} NOT INDEXED");
        let mut rows = db.prepare(&sql).unwrap();
        let columns = rows.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
        let rows = rows.query_map([], row).unwrap();
        all.extend(rows.map(Result::unwrap));
    }
    all
}
fn all(file: &Path) -> Vec<Vec<Value>> {
    let rest = ["knotrail_session", "knotrail_log", "knotrail_tick"];
    content(file, &[&DERIVED[..], &rest].concat())
}
/// The derived rows of the other session.
fn placed(file: &Path) -> i64 {
    let sql = "SELECT count(*) FROM knotrail_placed NOT INDEXED WHERE +session=2";
    let db = Connection::open(file).unwrap();
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}
/// Two saved sessions on a branch, and the index by last tick back to front.
fn damaged() -> Place {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("knotrail-again-{}-{n}", process::id()));
    fs::create_dir(&dir).unwrap();
    let place = Place(dir);
    let file = place.file();
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let edits: Vec<Edit> = (1..=NODES).map(put).collect();
    let first = commit(&store, &[], &edits).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
    for (number, name) in (0..).zip(NAMES) {
        let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
        for tick in 0..3 {
            let value = 10 * number + tick;
            let told = (1..=NODES).map(|node| (node, value + node));
            session.observe(&graph, told).unwrap();
        }
        sessions.save(&mut repo, name, &mut session).unwrap();
    }
    drop((sessions, repo));
    let root = "SELECT rootpage FROM sqlite_schema WHERE name='knotrail_placed_until'";
    let root: i64 = Connection::open(&file)
        .unwrap()
        .query_row(root, [], |r| r.get(0))
        .unwrap();
    let mut bytes = fs::read(&file).unwrap();
    let page = &mut bytes[(root as usize - 1) * PAGE..][..PAGE];
    assert_eq!(page[0], 0x0a, "a single page");
    let rows = usize::from(u16::from_be_bytes([page[3], page[4]]));
    page[8..8 + 2 * rows].as_chunks_mut::<2>().0.reverse();
    fs::write(&file, bytes).unwrap();
    assert!(NAMES.iter().all(|name| audit(&file, name).is_err()));
    place
}
/// Go on with one session, and let somebody else do this between the attempts.
fn meanwhile(
    place: &Place,
    branch: Option<&str>,
    during: impl Fn(&Path) + Send + 'static,
) -> Result<(), Failed> {
    let (file, met) = (place.file(), Arc::new(AtomicBool::new(false)));
    let (mut repo, sessions) = shelf(&file);
    let mut mine = open(&repo, &sessions, NAMES[0]);
    correct(&repo, &mut mine, 77);
    let (seen, at) = (met.clone(), file.clone());
    *super::lock(&sessions.during) = Some(Box::new(move |moment| {
        if moment == Moment::Between {
            seen.store(true, Ordering::Relaxed);
            during(&at);
        }
    }));
    let saved = sessions.save_on(&mut repo, NAMES[0], branch, &mut mine.0);
    assert!(met.load(Ordering::Relaxed), "it began once only");
    saved
}
/// Somebody else goes on with a session, which repairs the tables as well.
fn go_on(file: &Path, name: &str, value: u64) {
    let (mut repo, sessions) = shelf(file);
    let mut session = open(&repo, &sessions, name);
    correct(&repo, &mut session, value);
    let store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, session.1).unwrap();
    // If the first save drops what is damaged, the session gives up what it took of that, and
    // shares it again when it has computed it.
    for _ in 0..2 {
        session.0.settle(&graph).unwrap();
        sessions.save(&mut repo, name, &mut session.0).unwrap();
    }
    // All of it is back, here and for whoever opens it: nothing runs.
    let (mut again, _) = open(&repo, &sessions, name);
    for session in [&mut session.0, &mut again] {
        session.settle(&graph).unwrap();
        assert_eq!(session.spent().physical.operations, 0);
        assert_eq!(session.value(0, 1), Some(&value));
    }
}
fn told(number: u64, corrected: Option<u64>) -> Vec<Option<u64>> {
    let place = |tick, node| 10 * number + tick + node;
    let ticks = (0..3).flat_map(|tick| (1..=NODES).map(move |node| (tick, node)));
    ticks
        .map(|(tick, node)| corrected.filter(|_| tick == 0).or(Some(place(tick, node))))
        .collect()
}
fn is_stale(saved: &Result<(), Failed>) -> bool {
    matches!(saved, Err(Failed::Store(Failure::Graph(Error::Stale))))
}
#[test]
fn nobody_else_writes() {
    let place = damaged();
    meanwhile(&place, None, |_| ()).unwrap();
    let file = place.file();
    assert_eq!(values(&file, NAMES[0]), told(0, Some(77)));
    assert_eq!(values(&file, NAMES[1]), told(1, None));
    is_clean(&file);
}
#[test]
fn the_same_session_was_saved_by_somebody_else() {
    let place = damaged();
    let saved = meanwhile(&place, None, |file| {
        go_on(file, NAMES[0], 88);
        fs::write(file.with_extension("then"), format!("{:?}", all(file))).unwrap();
    });
    assert!(is_stale(&saved), "{saved:?}");
    let file = place.file();
    let then = fs::read_to_string(file.with_extension("then")).unwrap();
    assert_eq!(format!("{:?}", all(&file)), then);
    assert_eq!(values(&file, NAMES[0]), told(0, Some(88)));
    audit(&file, NAMES[0]).unwrap();
}
#[test]
fn another_session_was_saved_and_keeps_its_rows() {
    let place = damaged();
    meanwhile(&place, None, |file| {
        go_on(file, NAMES[1], 88);
        assert!(placed(file) > 0);
    })
    .unwrap();
    let file = place.file();
    assert!(placed(&file) > 0);
    assert_eq!(values(&file, NAMES[0]), told(0, Some(77)));
    assert_eq!(values(&file, NAMES[1]), told(1, Some(88)));
    is_clean(&file);
}
#[test]
fn the_rows_were_repaired_and_stay() {
    let place = damaged();
    meanwhile(&place, None, |file| {
        let (mut repo, sessions) = shelf(file);
        sessions.forget_results(&mut repo).unwrap();
        go_on(file, NAMES[1], 88);
        assert!(placed(file) > 0);
    })
    .unwrap();
    let file = place.file();
    assert!(placed(&file) > 0);
    assert_eq!(values(&file, NAMES[0]), told(0, Some(77)));
    is_clean(&file);
}
#[test]
fn the_branch_moved_and_nothing_is_dropped() {
    let place = damaged();
    let before = all(&place.file());
    let saved = meanwhile(&place, Some("main"), |file| {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        let tip = repo.head("main").unwrap().unwrap();
        let next = commit(&store, &[tip], &[put(9)]).unwrap();
        repo.publish("main", &next, &[]).unwrap();
    });
    assert!(is_stale(&saved), "{saved:?}");
    let file = place.file();
    assert!(all(&file) == before);
    assert_eq!(values(&file, NAMES[0]), told(0, None));
}
#[test]
fn the_repository_was_compacted() {
    let place = damaged();
    meanwhile(&place, Some("main"), |file| {
        let (mut repo, sessions) = shelf(file);
        let store = repo.load(Verify::Now).unwrap();
        let refused = repo.compact(&store, &[], 9);
        assert!(matches!(refused, Err(Failure::File(_))), "{refused:?}");
        sessions.forget_results(&mut repo).unwrap();
        repo.compact(&store, &[], 9).unwrap();
    })
    .unwrap();
    let file = place.file();
    assert_eq!(values(&file, NAMES[0]), told(0, Some(77)));
    assert_eq!(values(&file, NAMES[1]), told(1, None));
    is_clean(&file);
}
/// Runs in a process of its own, which the test after this one starts.
#[test]
fn a_copy_dies_in_its_second_attempt() {
    let Some(file) = env::var_os(FILE) else {
        return;
    };
    let died = Path::new(&file).with_extension("died");
    let (mut repo, sessions) = shelf(Path::new(&file));
    let mut theirs = open(&repo, &sessions, NAMES[1]);
    correct(&repo, &mut theirs, 88);
    *super::lock(&sessions.during) = Some(Box::new(move |moment| {
        if moment == Moment::Written {
            fs::write(&died, []).unwrap();
            process::abort();
        }
    }));
    _ = sessions.save(&mut repo, NAMES[1], &mut theirs.0);
}
#[test]
fn the_other_died_in_its_second_attempt() {
    let place = damaged();
    meanwhile(&place, None, |file| {
        let before = all(file);
        let copy = Command::new(env::current_exe().unwrap())
            .args(["--exact", COPY])
            .env(FILE, file)
            .output()
            .unwrap();
        let died = file.with_extension("died").exists();
        assert!(died && !copy.status.success(), "{copy:?}");
        assert!(all(file) == before);
    })
    .unwrap();
    let file = place.file();
    assert_eq!(values(&file, NAMES[0]), told(0, Some(77)));
    assert_eq!(values(&file, NAMES[1]), told(1, None));
    is_clean(&file);
}
/// The disk is full while the results are damaged. This is not taken for damage.
#[test]
fn a_full_disk_drops_nothing() {
    let place = damaged();
    let (file, before) = (place.file(), all(&place.file()));
    let (mut repo, sessions) = shelf(&file);
    let mut mine = open(&repo, &sessions, NAMES[0]);
    for value in 0..2000 {
        correct(&repo, &mut mine, value);
    }
    *super::lock(&sessions.during) = Some(Box::new(|_| panic!("it began again")));
    repo.stay_this_long().unwrap();
    let saved = sessions.save(&mut repo, NAMES[0], &mut mine.0);
    let Err(Failed::Store(Failure::Database(full))) = &saved else {
        panic!("{saved:?}");
    };
    assert_eq!(
        full.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DiskFull)
    );
    assert!(all(&file) == before);
    // With room again it goes on.
    drop(repo);
    let (mut repo, sessions) = shelf(&file);
    sessions.save(&mut repo, NAMES[0], &mut mine.0).unwrap();
    assert_eq!(values(&file, NAMES[0]), told(0, Some(1999)));
}
