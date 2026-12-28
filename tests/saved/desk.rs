//! A repository with the graph of the other tests, and what is saved beside it.
use crate::{
    saved::{graph, Bytes, Sums, NODES},
    scratch::Scratch,
};
use knotrail::{
    compute::{
        tables::{self, Failed},
        Options, Session, Sessions,
    },
    ordered2::{commit, Body, Commit, Durability, Edit, Failure, Graph, Repository, Store},
    Pin,
};
use rusqlite::Connection;
use std::sync::Arc;

pub const NAME: &str = "main";
#[allow(dead_code)]
pub const OTHER: &str = "other";
pub const ROOMY: u64 = 1 << 20;

pub struct Desk {
    pub scratch: Scratch,
    pub repo: Repository,
    pub store: Store<'static>,
    pub tip: Pin,
}
#[allow(dead_code)]
impl Desk {
    /// The graph of the other tests, published.
    pub fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let tip = graph(&mut store);
        // No branch has it, so that a branch can be made with a session.
        repo.compact(&store, &[tip], 9).unwrap();
        Self {
            scratch,
            repo,
            store,
            tip,
        }
    }
    pub fn sessions(&mut self, room: u64) -> Arc<Sessions<Bytes>> {
        Arc::new(Sessions::of(&mut self.repo, Bytes, room).unwrap())
    }
    pub fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    pub fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    pub fn run(&self, sql: &str) -> usize {
        self.db().execute(sql, []).unwrap()
    }
    pub fn count(&self, sql: &str) -> i64 {
        self.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    pub fn audit(&self) -> Result<(), Failed> {
        self.audit_of(NAME)
    }
    pub fn audit_of(&self, name: &str) -> Result<(), Failed> {
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &self.repo.lineage(), name).map(|_| ())
    }
    pub fn open(&self, sessions: &Arc<Sessions<Bytes>>, options: Options) -> Session<Sums> {
        let opened = sessions.open(&self.repo, NAME, Sums, &self.store, options);
        opened.unwrap().unwrap()
    }
}
/// What the database or the files said. Anything else is no failure of storage.
#[allow(dead_code)]
pub fn stored(saved: Result<(), Failed>) -> Result<(), Failure> {
    saved.map_err(|failed| match failed {
        Failed::Store(failure) => failure,
        other => panic!("{other:?}"),
    })
}
/// One occurrence more than the graph of this tip has.
#[allow(dead_code)]
pub fn wider(store: &Store<'_>, tip: Pin) -> Commit {
    let edit = Edit::PutNode(NODES + 1, Body::new("Sum", 1, &[]).unwrap());
    commit(store, &[tip], &[edit]).unwrap()
}
