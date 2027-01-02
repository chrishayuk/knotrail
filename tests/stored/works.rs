//! What the power is cut during: a few steps on the files of one directory, what
//! each of them leaves, and how to go on after any of them.
use super::{
    calls::trace,
    saved::{self, Bytes, Sums, LIMITS, NAME, ROOMY},
    stored::*,
};
use knotrail::{
    compute::{Evolution, Session, Sessions},
    ordered2::*,
    Pin,
};
use rusqlite::Connection;
use std::{collections::BTreeSet, fmt::Debug, fs, io, path::Path, sync::Arc};

/// The only use of a node, which leads to the next one.
#[cfg(feature = "dense")]
fn one(owner: u64) -> EdgeDecl {
    EdgeDecl {
        id: owner,
        target: 1 + owner % NODES,
        port: 0,
        weight: 1.0,
        body: Body::new("next", 1, &[]).unwrap(),
    }
}
/// What somebody finds who opens the files again.
#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    /// Exactly what this step left, complete and verified. Zero is the start.
    Step(usize),
    /// An error.
    Refused(String),
    /// No error, and nothing that any step left.
    Damaged(String),
}
pub trait Work {
    fn name(&self) -> &str;
    /// Where it starts. All of this is safe.
    fn files(&self) -> &Scratch;
    /// How many steps somebody is told about.
    fn steps(&self) -> usize;
    /// The last step that no loss of power undoes once so many are done, if syncs
    /// only reach the cache of the device.
    fn safe(&self, done: usize) -> usize {
        done
    }
    /// Do all of it, close, and say each time that a step is done.
    fn act(&self, dir: &Path);
    fn look(&self, dir: &Path) -> Look;
    /// Do what is left after this step, close and look.
    fn go_on(&self, dir: &Path, step: usize) -> Look;
}
fn refused(error: impl Debug) -> Look {
    Look::Refused(format!("{error:?}"))
}
/// What SQLite itself says about a file. The engine does not ask this.
fn is_sound(file: &Path) -> bool {
    let db = Connection::open(file).unwrap();
    let said = db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0));
    said.is_ok_and(|said| said == "ok")
}

// ---- Repositories ----

const WHY: &str = "why";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Create,
    /// The first commit, in a pack.
    Import,
    Branch,
    Main,
    Side,
    Next,
    NextPacked,
    /// The sixteenth small segment, which joins all of them.
    Join,
    /// A commit, with a row in a table of the caller in the same transaction.
    Rows,
    Compact,
    /// Into the dense form.
    #[cfg(feature = "dense")]
    CompactDense,
    /// A commit made from what the repository has. Only such a one can be written as
    /// changes of older chunks, and only in a dense repository.
    #[cfg(feature = "dense")]
    Later,
    /// The same, published in packs: made ready before the lock, and named under it.
    #[cfg(feature = "dense")]
    LaterPacked,
    /// A new graph imported into the dense form while its rows arrive.
    #[cfg(feature = "dense")]
    ImportDense,
    /// The same for uses: one for every node at first, and then another target for one.
    #[cfg(feature = "dense")]
    Uses,
    /// Leave out an index, whose packs can be deleted then.
    #[cfg(feature = "dense")]
    DropIndex,
    /// Build it again.
    #[cfg(feature = "dense")]
    BuildIndex,
    Backup,
    /// Delete the packs that a compaction replaced, as its caller may.
    Sweep,
    /// Close, while a store that reads on use still has the database open. When it
    /// goes, it is the last one and moves the log to the database.
    Lend,
    /// Close and open. Nobody is told that anything was kept.
    Reopen,
    /// What SQLite does by itself once the log has a thousand pages: move them to
    /// the database. The next commit begins the log anew, over the old one.
    Checkpoint,
}
impl Step {
    fn is_told(&self) -> bool {
        !matches!(
            self,
            Step::Sweep | Step::Lend | Step::Reopen | Step::Checkpoint
        )
    }
}
/// Everything that a repository shows, all of it verified.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    heads: Heads,
    notes: Vec<Vec<u8>>,
    packs: BTreeSet<Pin>,
    /// Which indexes are left out.
    without: String,
    /// The level of each segment in the database.
    levels: Vec<i64>,
    /// How many rows the table of the caller has.
    rows: i64,
    backup: Option<Heads>,
}
pub struct History {
    name: String,
    durability: Durability,
    sample: Sample,
    /// A branch of its own with many small commits. The last is not published.
    small: Vec<Commit>,
    files: Scratch,
    steps: Vec<Step>,
    /// What each step leaves. None is no repository at all.
    states: Vec<Option<Seen>>,
}
impl History {
    /// Work on a repository that is there, or on a new one if it begins with
    /// [`Step::Create`].
    pub fn new(durability: Durability, steps: &[Step]) -> Self {
        let sample = Sample::new();
        let files = match steps[0] {
            Step::Create => Scratch::new("power"),
            _ => sample.left_behind("power"),
        };
        let small = small();
        let files = match steps[0] {
            Step::Join | Step::Rows => prepared(&files, &small),
            _ => files,
        };
        let mut history = Self {
            name: format!("{steps:?} with {durability:?}"),
            durability,
            sample,
            small,
            files,
            steps: steps.into(),
            states: vec![],
        };
        history.states = history.states_of_all_steps();
        history
    }
    /// Whether the first step left one segment of the next level.
    pub fn has_joined(&self) -> bool {
        let levels = |n: usize| self.states[n].as_ref().map(|seen| seen.levels.clone());
        levels(0) == Some(vec![0; 15]) && levels(1) == Some(vec![1])
    }
    /// Whether the backup that this work makes has chunks that are written as changes.
    #[cfg(feature = "dense")]
    pub fn has_changes(&self) -> bool {
        let live = self.files.copy("power");
        let mut repo = None;
        for step in &self.steps {
            self.step(*step, &mut repo, &live.0).unwrap();
        }
        let db = Connection::open(backup_in(&live.0)).unwrap();
        let sql = "SELECT EXISTS(SELECT 1 FROM knotrail_part
            WHERE CAST(substr(data,1,8) AS TEXT) IN ('KTSEG005','KTSEG006'))";
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn is_new(&self) -> bool {
        self.steps[0] == Step::Create
    }
    fn states_of_all_steps(&self) -> Vec<Option<Seen>> {
        let live = self.files.copy("power");
        let mut out = vec![self.see(&live.0).unwrap()];
        let mut repo = None;
        for step in &self.steps {
            self.step(*step, &mut repo, &live.0).unwrap();
            if step.is_told() {
                out.push(self.see(&live.0).unwrap());
            }
        }
        // Otherwise one could be taken for the other.
        for (n, state) in out.iter().enumerate() {
            assert!(!out[..n].contains(state), "{:?}", self.steps);
        }
        out
    }
    fn open(&self, dir: &Path) -> Result<Repository, Failure> {
        Repository::open(&dir.join("graph"), self.durability)
    }
    fn step(&self, step: Step, repo: &mut Option<Repository>, dir: &Path) -> Result<(), Failure> {
        let file = &dir.join("graph");
        if step == Step::Create {
            let create = || Repository::create(file, self.durability);
            *repo = Some(match create() {
                // Nobody can tell whose it is without its beginning. Do what the refusal says.
                Err(Failure::Io(e)) if e.kind() == io::ErrorKind::Interrupted => {
                    assert!(
                        e.to_string().contains("delete the file and its journal"),
                        "{e}"
                    );
                    for name in ["graph", "graph-journal"] {
                        fs::remove_file(dir.join(name))?;
                    }
                    create()?
                }
                created => created?,
            });
            return Ok(());
        }
        if step == Step::Reopen || repo.is_none() {
            // First closed, and only then opened.
            *repo = None;
            *repo = Some(self.open(dir)?);
        }
        if step == Step::Lend {
            let store = repo.as_ref().unwrap().load(Verify::OnRead)?;
            *repo = None;
            drop(store);
            return Ok(());
        }
        let repo = repo.as_mut().unwrap();
        let sample = &self.sample;
        let note = Note {
            kind: WHY.into(),
            data: WHY.into(),
        };
        match step {
            Step::Create | Step::Lend | Step::Reopen => {}
            Step::Import => _ = repo.publish_packed(MAIN, &sample.first, &[])?,
            Step::Branch => _ = repo.branch(SIDE, MAIN)?,
            Step::Main => _ = repo.publish(MAIN, &sample.main, &[])?,
            Step::Side => _ = repo.publish(SIDE, &sample.side, &[])?,
            Step::Next => _ = repo.publish(MAIN, &sample.next, &[note])?,
            Step::NextPacked => _ = repo.publish_packed(MAIN, &sample.next, &[note])?,
            Step::Join => _ = repo.publish(SMALL, self.small.last().unwrap(), &[])?,
            Step::Rows => _ = repo.publish(MAIN, &sample.next, &[note])?,
            Step::Compact => _ = repo.compact(&repo.load(Verify::Now)?, &[], LIMIT)?,
            #[cfg(feature = "dense")]
            Step::CompactDense => {
                _ = repo.compact_dense(&repo.load(Verify::Now)?, &[], LIMIT)?;
            }
            #[cfg(feature = "dense")]
            Step::Later => {
                let store = repo.load(Verify::OnRead)?;
                let tip = repo.head(MAIN)?.unwrap();
                // Another value each time, and the same one whenever this is done again.
                let value = 1000 + i64::from(tip[0]);
                let next = commit(&store, &[tip], &[put(1, value), put(NODES, value)])?;
                repo.publish(MAIN, &next, &[])?;
            }
            #[cfg(feature = "dense")]
            Step::LaterPacked => {
                let store = repo.load(Verify::OnRead)?;
                let tip = repo.head(MAIN)?.unwrap();
                let value = 2000 + i64::from(tip[0]);
                let edits: Vec<_> = (1..=NODES).step_by(3).map(|id| put(id, value)).collect();
                let next = commit(&store, &[tip], &edits)?;
                repo.publish_packed(MAIN, &next, &[])?;
            }
            #[cfg(feature = "dense")]
            Step::ImportDense => {
                let row = |id: u64| {
                    let Edit::PutNode(_, body) = put(id, i64::try_from(id).unwrap()) else {
                        unreachable!()
                    };
                    Ok((id, body, vec![one(id)]))
                };
                _ = repo.import_dense(MAIN, [7; 32], (1..=NODES).map(row), &[])?;
            }
            #[cfg(feature = "dense")]
            Step::Uses => {
                let store = repo.load(Verify::OnRead)?;
                let tip = repo.head(MAIN)?.unwrap();
                let edits = match Graph::open(&store, tip)?.row(1)?.uses().first() {
                    Some(first) => {
                        let mut first = first.declaration();
                        first.target = 1 + first.target % NODES;
                        vec![Edit::ReplaceEdge(first)]
                    }
                    None => (1..=NODES)
                        .map(|id| Edit::SetRow(id, vec![one(id)]))
                        .collect(),
                };
                let next = commit(&store, &[tip], &edits)?;
                repo.publish(MAIN, &next, &[])?;
            }
            #[cfg(feature = "dense")]
            Step::DropIndex => _ = repo.drop_index(Derived::Incoming)?,
            #[cfg(feature = "dense")]
            Step::BuildIndex => _ = repo.build_index(Derived::Incoming, 1_000)?,
            Step::Backup => _ = repo.backup(&backup_in(dir))?,
            Step::Sweep => {
                for path in repo.unreferenced()? {
                    fs::remove_file(path)?;
                }
            }
            Step::Checkpoint => {
                let db = Connection::open(file)?;
                let is_device = self.durability == Durability::Device;
                db.pragma_update(None, "checkpoint_fullfsync", true)?;
                db.pragma_update(None, "fullfsync", is_device)?;
                db.pragma_update(None, "synchronous", "FULL")?;
                db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
            }
        }
        Ok(())
    }
    fn see(&self, dir: &Path) -> Result<Option<Seen>, Failure> {
        let repo = match quick(&dir.join("graph")) {
            Err(Failure::Io(e)) if self.is_new() && is_absent(&e) => return Ok(None),
            // Made in part. The advice is to create it again, and going on does that.
            Err(Failure::Io(e)) if self.is_new() && e.kind() == io::ErrorKind::Interrupted => {
                return Ok(None);
            }
            repo => repo?,
        };
        let copy = backup_in(dir);
        let db = Connection::open(dir.join("graph"))?;
        let mut levels = db.prepare("SELECT level FROM knotrail_segment ORDER BY sequence")?;
        let levels = levels
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let has_rows = "SELECT count(*) FROM sqlite_schema WHERE name='caller'";
        let rows = match db.query_row(has_rows, [], |r| r.get(0))? {
            0 => 0,
            _ => db.query_row("SELECT count(*) FROM caller", [], |r| r.get(0))?,
        };
        #[cfg(feature = "dense")]
        let without = repo.without()?;
        #[cfg(not(feature = "dense"))]
        let without: Vec<()> = vec![];
        let mut packs = BTreeSet::new();
        for pack in repo.packs()? {
            // An index that is being built is in its pack before it counts as there. Whoever
            // goes on then builds it with that.
            if without.is_empty() || !is_of_incoming(&pack.path)? {
                packs.insert(pack.pin);
            }
        }
        Ok(Some(Seen {
            without: format!("{without:?}"),
            packs,
            levels,
            rows,
            heads: check_all(&repo)?,
            notes: repo.notes(WHY)?,
            backup: match copy.try_exists()? {
                true => Some(check_all(&quick(&copy)?)?),
                false => None,
            },
        }))
    }
}
/// Whether the first block of a dense pack has chunks of the index that says who uses what.
/// Each index has packs of its own, so then nothing else is in there.
fn is_of_incoming(pack: &Path) -> io::Result<bool> {
    /// Without a table of places and with one.
    const MAGICS: [&[u8]; 2] = [b"KTSEG004", b"KTSEG007"];
    /// Behind what a chunk begins with.
    const LETTER: usize = 5;
    let bytes = fs::read(pack)?;
    let after = MAGICS.iter().find_map(|magic| bytes.strip_prefix(*magic));
    Ok(match after {
        // Chunks in columns, with the letter of their map.
        Some([1, letter, ..]) => *letter == b'R',
        // One object as it is, with its length: the empty root.
        Some([0, 1, _, object @ ..]) => object.get(LETTER) == Some(&b'R'),
        _ => false,
    })
}
const SMALL: &str = "small";
/// With the two of the sample they are sixteen.
fn small() -> Vec<Commit> {
    let (mut store, mut tip, mut out) = (Store::new(), None, vec![]);
    for n in 0..14 {
        let next = commit(&store, tip.as_slice(), &[put(1, 100 + n)]).unwrap();
        tip = Some(next.clone().admit(&mut store).unwrap());
        out.push(next);
    }
    out
}
/// All small commits but the last, and a table of the caller. The transaction
/// that moves the main branch writes a row there. The hook for that is private
/// to the crate, so a trigger stands in for it here.
fn prepared(files: &Scratch, small: &[Commit]) -> Scratch {
    let live = files.copy("power");
    let mut repo = quick(&live.file()).unwrap();
    for commit in &small[..small.len() - 1] {
        repo.publish(SMALL, commit, &[]).unwrap();
    }
    let db = Connection::open(live.file()).unwrap();
    db.execute_batch(
        "CREATE TABLE caller(tip BLOB) STRICT;
         CREATE TRIGGER caller_writes AFTER UPDATE OF tip ON knotrail_head
         WHEN new.branch='main' BEGIN INSERT INTO caller VALUES(new.tip); END;",
    )
    .unwrap();
    let left = live.copy("power");
    drop((db, repo));
    left
}
/// The file is not there, or it is there and never became a repository.
fn is_absent(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::Unsupported
    )
}
impl Work for History {
    fn name(&self) -> &str {
        &self.name
    }
    fn files(&self) -> &Scratch {
        &self.files
    }
    fn steps(&self) -> usize {
        self.states.len() - 1
    }
    /// Whatever moves the log to the database, and a compaction, brings all that
    /// was done before to the medium.
    fn safe(&self, done: usize) -> usize {
        let (mut told, mut safe) = (0, 0);
        for step in &self.steps {
            if told == done {
                break;
            }
            told += usize::from(step.is_told());
            use Step::{Checkpoint, Compact, Create, Lend, Reopen};
            if matches!(step, Create | Compact | Checkpoint | Lend | Reopen) {
                safe = told;
            }
        }
        safe
    }
    fn act(&self, dir: &Path) {
        let mut repo = None;
        for step in &self.steps {
            self.step(*step, &mut repo, dir).unwrap();
            if step.is_told() {
                trace::done();
            }
        }
    }
    fn look(&self, dir: &Path) -> Look {
        let seen = match self.see(dir) {
            Ok(seen) => seen,
            Err(e) => return refused(e),
        };
        let files = [dir.join("graph"), backup_in(dir)];
        if seen.is_some() && !files.iter().filter(|f| f.exists()).all(|f| is_sound(f)) {
            return Look::Damaged("SQLite finds the file damaged".into());
        }
        match self.states.iter().position(|state| *state == seen) {
            Some(step) => Look::Step(step),
            None => Look::Damaged(format!("{seen:?}")),
        }
    }
    fn go_on(&self, dir: &Path, step: usize) -> Look {
        let (mut repo, mut told) = (None, 0);
        for one in &self.steps {
            if told >= step {
                if let Err(e) = self.step(*one, &mut repo, dir) {
                    return refused(e);
                }
            }
            told += usize::from(one.is_told());
        }
        drop(repo);
        self.look(dir)
    }
}

// ---- Saved sessions and evolutions ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saves {
    Sessions,
    Evolutions,
}
enum Live {
    Session(Session<Sums>),
    Evolution(Evolution<Sums>),
}
impl Live {
    fn session(&self) -> &Session<Sums> {
        match self {
            Live::Session(session) => session,
            Live::Evolution(evolution) => evolution.session(),
        }
    }
}
/// Each step observes one more tick and saves.
pub struct Saving {
    name: String,
    files: Scratch,
    what: Saves,
    /// Saved before the work begins.
    before: u64,
    steps: u64,
}
impl Saving {
    /// In a repository that has the graph, and no session if nothing was saved before.
    pub fn new(what: Saves, before: u64, steps: u64) -> Self {
        let live = Scratch::new("power");
        let mut repo = Repository::create(&live.0.join(SAVED), Durability::Device).unwrap();
        let mut store = Store::new();
        let tip = saved::graph(&mut store);
        repo.compact(&store, &[tip], 9).unwrap();
        let mut work = Self {
            name: format!("{what:?} after {before} ticks"),
            files: Scratch::new("power"),
            what,
            before,
            steps,
        };
        if before > 0 {
            let mut desk = Desk::over(repo).unwrap();
            let mut learner = work.resume(&mut desk).unwrap();
            work.save_up_to(before, &mut desk, &mut learner);
            // As a stopped process leaves it, with everything still in the log.
            work.files = live.copy("power");
        } else {
            // Closed, so it has no log, and the first save has to make one.
            drop(repo);
            work.files = live.copy("power");
        }
        work
    }
    /// What was saved, or a new one.
    fn resume(&self, desk: &mut Desk) -> Result<Live, Look> {
        let tip = saved::graph(&mut Store::new());
        let (repo, store) = (&desk.repo, &mut desk.store);
        Ok(match self.what {
            Saves::Sessions => {
                let found = desk.sessions.open(repo, NAME, Sums, store, LIMITS);
                let graph = Graph::open(store, tip).map_err(refused)?;
                let found = found.map_err(refused)?;
                Live::Session(found.unwrap_or_else(|| Session::new(Sums, &graph, LIMITS).unwrap()))
            }
            Saves::Evolutions => {
                let found = desk
                    .sessions
                    .open_evolution(repo, NAME, Sums, store, LIMITS);
                let found = found.map_err(refused)?;
                let graph = Graph::open(store, tip).map_err(refused)?;
                let new = || Evolution::new(Sums, &graph, LIMITS).unwrap();
                Live::Evolution(found.unwrap_or_else(new))
            }
        })
    }
    fn save_up_to(&self, ticks: u64, desk: &mut Desk, live: &mut Live) {
        let Desk {
            repo,
            sessions,
            store,
        } = desk;
        for tick in live.session().ticks()..ticks {
            let values = [(1, tick + 1)];
            match live {
                Live::Session(session) => {
                    let graph = Graph::open(store, session.revision()).unwrap();
                    session.observe(&graph, values).unwrap();
                    sessions.save(repo, NAME, session).unwrap();
                }
                Live::Evolution(evolution) => {
                    evolution.observe(store, values).unwrap();
                    sessions.save_evolution(repo, NAME, evolution).unwrap();
                }
            }
            trace::done();
        }
    }
    fn causes(live: &mut Live, store: &Store<'_>) -> Vec<Pin> {
        match live {
            Live::Session(session) => {
                let graph = Graph::open(store, session.revision()).unwrap();
                _ = session.settle(&graph).unwrap();
            }
            Live::Evolution(evolution) => _ = evolution.settle(store).unwrap(),
        }
        let session = live.session();
        let places = (0..session.ticks()).flat_map(|t| (1..=saved::NODES).map(move |n| (t, n)));
        places.map(|(t, n)| session.cause(t, n).unwrap()).collect()
    }
    /// The same without saving anything.
    fn expected(&self, ticks: u64) -> Vec<Pin> {
        let mut store = Store::new();
        let tip = saved::graph(&mut store);
        let graph = Graph::open(&store, tip).unwrap();
        let values = 1..=ticks;
        let mut live = match self.what {
            Saves::Sessions => Live::Session(saved::observed(&graph, values)),
            Saves::Evolutions => {
                let mut evolution = Evolution::new(Sums, &graph, LIMITS).unwrap();
                for value in values {
                    evolution.observe(&mut store, [(1, value)]).unwrap();
                }
                Live::Evolution(evolution)
            }
        };
        Self::causes(&mut live, &store)
    }
}
/// The repository of [`Saving`].
const SAVED: &str = "sessions";
struct Desk {
    repo: Repository,
    sessions: Arc<Sessions<Bytes>>,
    store: Store<'static>,
}
impl Desk {
    fn open(dir: &Path) -> Result<Self, Failure> {
        Self::over(Repository::open(&dir.join(SAVED), Durability::Device)?)
    }
    fn over(mut repo: Repository) -> Result<Self, Failure> {
        let store = repo.load(Verify::Now)?;
        let sessions = Arc::new(Sessions::of(&mut repo, Bytes, ROOMY)?);
        Ok(Self {
            repo,
            sessions,
            store,
        })
    }
}
impl Work for Saving {
    fn name(&self) -> &str {
        &self.name
    }
    fn files(&self) -> &Scratch {
        &self.files
    }
    fn steps(&self) -> usize {
        self.steps as usize
    }
    fn act(&self, dir: &Path) {
        let mut desk = Desk::open(dir).unwrap();
        let mut live = self.resume(&mut desk).unwrap();
        self.save_up_to(self.before + self.steps, &mut desk, &mut live);
    }
    fn look(&self, dir: &Path) -> Look {
        let mut desk = match Desk::open(dir) {
            Ok(desk) => desk,
            Err(e) => return refused(e),
        };
        let mut live = match self.resume(&mut desk) {
            Ok(live) => live,
            Err(refused) => return refused,
        };
        let ticks = live.session().ticks();
        if Self::causes(&mut live, &desk.store) != self.expected(ticks) {
            return Look::Damaged("other results".into());
        }
        if desk.sessions.rejected() > 0 {
            return Look::Refused("a result is damaged".into());
        }
        if !is_sound(&dir.join(SAVED)) {
            return Look::Damaged("SQLite finds the file damaged".into());
        }
        match ticks.checked_sub(self.before) {
            Some(step) => Look::Step(step as usize),
            None => Look::Damaged(format!("only {ticks} ticks")),
        }
    }
    fn go_on(&self, dir: &Path, _: usize) -> Look {
        self.act(dir);
        self.look(dir)
    }
}
