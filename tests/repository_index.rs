#![cfg(all(feature = "compute", feature = "sqlite"))]
//! An index is another copy of what is in its table, and can be damaged alone. SQLite
//! believes it. The answer is what is in the table, or a refusal. A compaction beside such
//! an index is always refused, since it would drop rows by it.
#[path = "stored/named.rs"]
mod named;
#[allow(dead_code)]
mod saved;
mod stored;

use knotrail::{
    compute::{
        tables::{Failed, SessionRow},
        Evolution, Session, Sessions,
    },
    ordered2::*,
    Error, Pin,
};
use named::*;
use rusqlite::types::Value as Sql;
use saved::{live, observed, Bytes, Sums, LIMITS, NODES};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    ops::Range,
    path::Path,
    sync::Arc,
};
use stored::*;

// ---- A row more than in the table ----

/// The page of the index is from a later state, so SQLite takes a new note for one that
/// is there. The commit that was to come with it does not come either.
#[test]
fn a_note_that_only_an_index_has_is_never_said_to_be_kept() {
    type Act = fn(&mut Repository, &Sample, &[Note]) -> Result<(), Failure>;
    const INDEX: &str = "sqlite_autoindex_knotrail_note_1";
    let acts: [Act; 3] = [
        |repo, _, notes| repo.add_notes(notes),
        |repo, sample, notes| repo.publish(MAIN, &sample.next, notes).map(drop),
        |repo, sample, notes| repo.publish_packed(MAIN, &sample.next, notes).map(drop),
    ];
    let desk = Desk::new("more");
    let new = [note(WHY, "new")];
    for (number, act) in acts.iter().enumerate() {
        let [later, now] = ["later", "now"].map(|name| desk.scratch.copy(name));
        act(&mut quick(&later.file()).unwrap(), &desk.sample, &new).unwrap();
        let page = page_of(&later.file(), INDEX);
        assert_eq!(page_of(&now.file(), INDEX), page);
        let mut bytes = fs::read(now.file()).unwrap();
        bytes[page.clone()].copy_from_slice(&fs::read(later.file()).unwrap()[page]);
        fs::write(now.file(), bytes).unwrap();

        let mut repo = quick(&now.file()).unwrap();
        let before = (heads(&repo), repo.notes(WHY).unwrap());
        assert_eq!(before.1.len(), 2);
        let told = act(&mut repo, &desk.sample, &new);
        assert_eq!(damaged(told), Damage::Notes, "{number}");
        drop(repo);
        let repo = quick(&now.file()).unwrap();
        assert_eq!((heads(&repo), repo.notes(WHY).unwrap()), before, "{number}");
    }
}

// ---- A name that is another one there ----

const SESSION: &str = "hidden session";
const EVOLUTION: &str = "hidden evolution";
const KIND: &str = "hidden note";
type Rows = [Option<SessionRow>; 2];

/// A session, an evolution and a note. Nothing but these two names their commits.
struct Hidden {
    desk: Desk,
    /// Everything that was ever published.
    store: Store<'static>,
    commits: Vec<Pin>,
    rows: Rows,
    live: [Vec<Sql>; 2],
}
impl Hidden {
    fn new() -> Self {
        let desk = Desk::new("hidden");
        let mut repo = desk.open();
        let mut store = repo.load(Verify::Now).unwrap();
        let mut wider = |more| {
            let edit = Edit::PutNode(NODES + more, Body::new("Sum", 1, &[]).unwrap());
            let new = commit(&store, &[desk.runs], &[edit]).unwrap();
            new.admit(&mut store).unwrap()
        };
        let (one, other) = (wider(1), wider(2));
        repo.compact(&store, &[one, other], LIMIT).unwrap();

        let mut session = observed(&Graph::open(&store, one).unwrap(), [1, 2]);
        let begun = Evolution::new(Sums, &Graph::open(&store, other).unwrap(), LIMITS);
        let mut evolution = begun.unwrap();
        evolution.observe(&mut store, [(1, 3)]).unwrap();
        evolution.observe(&mut store, [(1, 4)]).unwrap();
        let learned = evolution.session().revision();
        assert_ne!(learned, other);
        desk.save(&mut repo, SESSION, &mut session);
        let sessions = sessions_of(&mut repo).unwrap();
        sessions
            .save_evolution(&mut repo, EVOLUTION, &mut evolution)
            .unwrap();
        repo.add_notes(&[note(KIND, "why")]).unwrap();
        // It keeps them because of the two, and nothing else.
        let store = repo.load(Verify::Now).unwrap();
        repo.compact(&store, &[], LIMIT).unwrap();
        let commits = vec![one, other, learned];
        assert!(have(&repo, &commits));
        Self {
            rows: rows(&repo, &sessions).unwrap(),
            live: [live(&session), live(evolution.session())],
            desk,
            store,
            commits,
        }
    }
}
type Shelf = Arc<Sessions<Bytes>>;
fn sessions_of(repo: &mut Repository) -> Option<Shelf> {
    Some(Arc::new(Sessions::of(repo, Bytes, 1 << 20).ok()?))
}
fn have(repo: &Repository, commits: &[Pin]) -> bool {
    let store = repo.load(Verify::Now).unwrap();
    let is_whole = |tip: &Pin| verify_history(&store, *tip, LIMIT).is_ok();
    commits.iter().all(is_whole)
}
fn rows(repo: &Repository, sessions: &Shelf) -> Result<Rows, Failed> {
    let look = |name| sessions.look(repo, name);
    Ok([look(SESSION)?, look(EVOLUTION)?])
}
fn notes(repo: &Repository) -> Result<bool, Failure> {
    Ok(repo.notes(KIND)? == [b"why"])
}

/// None if it is refused, and Some(None) if there is no such session.
#[allow(clippy::option_option)]
fn open(hidden: &Hidden, repo: &Repository, sessions: &Shelf) -> Option<Option<Session<Sums>>> {
    let opened = sessions.open(repo, SESSION, Sums, &hidden.store, LIMITS);
    let mut session = opened.ok()?;
    if let Some(session) = &mut session {
        let graph = Graph::open(&hidden.store, hidden.commits[0]).unwrap();
        session.settle(&graph).unwrap();
    }
    Some(session)
}

/// What somebody does with the damaged file. None if it is refused, and otherwise
/// whether it was right.
type Act = fn(&Hidden, &mut Repository, &Shelf, &Path) -> Option<bool>;
const ACTS: [(&str, Act); 8] = [
    ("look", |hidden, repo, sessions, _| {
        Some(rows(repo, sessions).ok()? == hidden.rows)
    }),
    ("notes", |_, repo, _, _| notes(repo).ok()),
    ("open", |hidden, repo, sessions, _| {
        let session = open(hidden, repo, sessions)?;
        Some(session.is_some_and(|session| live(&session) == hidden.live[0]))
    }),
    ("open the evolution", |hidden, repo, sessions, _| {
        let mut store = repo.load(Verify::Now).ok()?;
        let opened = sessions.open_evolution(repo, EVOLUTION, Sums, &mut store, LIMITS);
        Some(opened.ok()?.is_some_and(|mut evolution| {
            evolution.settle(&store).unwrap();
            live(evolution.session()) == hidden.live[1]
        }))
    }),
    ("go on", |hidden, repo, sessions, _| {
        let Some(mut session) = open(hidden, repo, sessions)? else {
            return Some(false);
        };
        let graph = Graph::open(&hidden.store, hidden.commits[0]).unwrap();
        session.observe(&graph, [(1, 5)]).unwrap();
        sessions.save(repo, SESSION, &mut session).ok()?;
        let [row, _] = rows(repo, sessions).ok()?;
        Some(row.is_some_and(|row| row.ticks == session.ticks()))
    }),
    // Somebody else has the name, so this is never saved.
    ("begin under the same name", |hidden, repo, sessions, _| {
        let graph = Graph::open(&hidden.store, hidden.commits[0]).unwrap();
        match sessions.save(repo, SESSION, &mut observed(&graph, [9])) {
            Ok(()) => Some(false),
            Err(Failed::Store(Failure::Graph(Error::Stale))) => Some(true),
            Err(_) => None,
        }
    }),
    // What it drops shows afterwards.
    ("compact", |hidden, repo, _, _| {
        repo.compact(&hidden.store, &[], LIMIT).ok()?;
        Some(true)
    }),
    ("backup", |hidden, repo, _, dir| {
        let mut copy = repo.backup(&backup_in(dir)).ok()?;
        let sessions = sessions_of(&mut copy).unwrap();
        // It has the log as it was, and refuses what is damaged there too.
        let is_same = rows(&copy, &sessions).ok()? == hidden.rows;
        Some(is_same && notes(&copy).unwrap() && have(&copy, &hidden.commits))
    }),
];
/// The names of all packs beside a database.
fn packs(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).unwrap();
    let names = all.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut packs: Vec<String> = names.filter(|name| name.ends_with(".pack")).collect();
    packs.sort();
    packs
}
fn named_sessions(file: &Path) -> i64 {
    let count = "SELECT count(*) FROM knotrail_session NOT INDEXED";
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row(count, [], |r| r.get(0)).unwrap()
}
/// SQLite finds that the index does not fit its table, so nothing is dropped any more. In a
/// recovered repository the index is made again, and a compaction keeps what it hid.
#[test]
fn what_an_index_hides_is_recovered_and_can_be_compacted() {
    let hidden = Hidden::new();
    let whole = fs::read(hidden.desk.scratch.file()).unwrap();
    for (name, table) in [(SESSION, "session"), (EVOLUTION, "session"), (KIND, "note")] {
        let copy = hidden.desk.scratch.copy("hidden-index");
        let file = copy.file();
        let index = page_of(&file, &format!("sqlite_autoindex_knotrail_{table}_1"));
        let mut names = whole[index.clone()].windows(name.len());
        let at = index.start + names.position(|bytes| bytes == name.as_bytes()).unwrap();
        let mut bytes = whole.clone();
        bytes[at + 1] ^= 1;
        fs::write(&file, &bytes).unwrap();
        let refused = quick(&file).unwrap().compact(&hidden.store, &[], LIMIT);
        assert!(
            matches!(refused, Err(Failure::File(_))),
            "{name}: {refused:?}"
        );
        assert!(bytes == fs::read(&file).unwrap(), "{name}");

        for (what, act) in ACTS {
            let dir = Scratch::new("hidden-recovered");
            let (mut new, done) = Repository::recover(&file, &dir.file()).unwrap();
            assert_eq!(done.indexes, 1, "{name}");
            assert!(bytes == fs::read(&file).unwrap(), "{name}");
            let sessions = sessions_of(&mut new).unwrap();
            assert_eq!(
                act(&hidden, &mut new, &sessions, &dir.0),
                Some(true),
                "{name}, {what}"
            );
            assert!(have(&new, &hidden.commits), "{name}, {what}");
            assert_eq!(
                named_sessions(&dir.file()),
                named_sessions(&file),
                "{name}, {what}"
            );
            assert_eq!(
                Repository::check_file(&dir.file()).unwrap(),
                [""; 0],
                "{name}, {what}"
            );
        }
    }
}
/// SQLite takes the numbers of all sessions from the index. One that no session has is
/// damage of the list, and not a row that SQLite did not find.
#[test]
fn a_number_that_only_an_index_has_is_named_as_damage() {
    let hidden = Hidden::new();
    let copy = hidden.desk.scratch.copy("other-number");
    let file = copy.file();
    let mut bytes = fs::read(&file).unwrap();
    let index = page_of(&file, "sqlite_autoindex_knotrail_session_1");
    let mut names = bytes[index.clone()].windows(EVOLUTION.len());
    let name = names.position(|bytes| bytes == EVOLUTION.as_bytes());
    // The number stands behind the name. Only 0 and 1 take no byte.
    let at = index.start + name.unwrap() + EVOLUTION.len();
    assert_eq!(bytes[at], 3);
    bytes[at] = 66;
    fs::write(&file, &bytes).unwrap();

    let mut repo = quick(&file).unwrap();
    let sessions = sessions_of(&mut repo).unwrap();
    let mut session = open(&hidden, &repo, &sessions).unwrap().unwrap();
    let graph = Graph::open(&hidden.store, hidden.commits[0]).unwrap();
    session.observe(&graph, [(1, 5)]).unwrap();
    let before = rows(&repo, &sessions).unwrap();
    let refused = sessions.save(&mut repo, SESSION, &mut session);
    let is_named = matches!(
        refused,
        Err(Failed::Store(Failure::Damaged(Damage::Sessions)))
    );
    assert!(is_named, "{refused:?}");
    assert_eq!(rows(&repo, &sessions).unwrap(), before);
}
/// One of the two is changed, before the repository is opened or while it is open.
#[test]
fn a_name_that_changed_in_an_index_alone_does_not_hide_the_row() {
    let hidden = Hidden::new();
    let whole = fs::read(hidden.desk.scratch.file()).unwrap();
    let indexes: [Range<usize>; 2] = ["session", "note"].map(|table| {
        let index = format!("sqlite_autoindex_knotrail_{table}_1");
        page_of(&hidden.desk.scratch.file(), &index)
    });
    let expected = named_sessions(&hidden.desk.scratch.file());
    let (mut wrong, mut outcomes) = (vec![], [0, 0]);
    for name in [SESSION, EVOLUTION, KIND] {
        let places = whole.windows(name.len()).enumerate();
        let places = places.filter(|(_, bytes)| *bytes == name.as_bytes());
        let places: Vec<usize> = places.map(|(at, _)| at).collect();
        let is_in_index = |at: usize| indexes.iter().any(|page| page.contains(&at));
        assert!(places.iter().any(|at| is_in_index(*at)), "{name}");
        assert!(places.iter().any(|at| !is_in_index(*at)), "{name}");
        for (at, is_open, (what, act)) in places.iter().flat_map(|at| {
            let both = [false, true].into_iter();
            both.flat_map(move |is_open| ACTS.map(|act| (*at, is_open, act)))
        }) {
            let copy = hidden.desk.scratch.copy("hidden-copy");
            let file = copy.file();
            let open = || {
                let mut repo = quick(&file).unwrap();
                let sessions = sessions_of(&mut repo);
                (repo, sessions)
            };
            let before = is_open.then(open);
            // Closing it would take the locks of SQLite away.
            let mut bytes = fs::File::options()
                .read(true)
                .write(true)
                .open(&file)
                .unwrap();
            bytes.seek(SeekFrom::Start(at as u64 + 1)).unwrap();
            bytes.write_all(&[whole[at + 1] ^ 1]).unwrap();
            // Whoever has it open reads its pages again after this.
            let db = rusqlite::Connection::open(&file).unwrap();
            db.execute_batch("PRAGMA user_version=1").unwrap();
            let (mut repo, sessions) = before.unwrap_or_else(open);
            let mut stored = || {
                let mut all = vec![];
                bytes.seek(SeekFrom::Start(0)).unwrap();
                bytes.read_to_end(&mut all).unwrap();
                (
                    all,
                    fs::read(copy.0.join("graph-wal")).unwrap(),
                    packs(&copy.0),
                )
            };
            let said = match what == "compact" && is_in_index(at) {
                // SQLite's own check finds this, and then nothing may be dropped.
                true => {
                    let before = stored();
                    let refused = repo.compact(&hidden.store, &[], LIMIT);
                    let is_named = matches!(refused, Err(Failure::File(_)));
                    Some(is_named && stored() == before)
                }
                false => sessions
                    .as_ref()
                    .and_then(|sessions| act(&hidden, &mut repo, sessions, &copy.0)),
            };
            outcomes[usize::from(said.is_some())] += 1;
            let is_right = match is_in_index(at) {
                true => said == Some(true),
                false => said != Some(false),
            };
            drop((sessions, repo, db, bytes));
            // Nothing was dropped, and no name was given a second time.
            let count = named_sessions(&file);
            let is_there = have(&quick(&file).unwrap(), &hidden.commits);
            if !is_right || count != expected || !is_there {
                let at = format!("{name} at {at}, open {is_open}, {what}");
                wrong.push(format!("{at}: {said:?}, {count} rows, commits {is_there}"));
            }
        }
    }
    println!("{} refused, {} answered", outcomes[0], outcomes[1]);
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(outcomes[0] > 0);
}
