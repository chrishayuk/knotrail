#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Results that v0.9.0 wrote after somebody was found to be wrong. It does not know of the
//! table of refutations, so nobody compared them, and no later save may vouch for them.
//!
//! `tests/data/foreign-0.9.0.db` was made by this file, which compiles with v0.9.0 too:
//! `FILE=... STAGE=1 cargo test --all-features --test foreign_results -- --ignored` in the
//! released v0.9.0, STAGE=2 in the version that made the table, and STAGE=3 in v0.9.0 again.
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Pin};
use scratch::Scratch;
use std::{env, fs, path::Path, sync::Arc};

const FOREIGN: &[u8] = include_bytes!("data/foreign-0.9.0.db");
const ROOMY: u64 = 1 << 20;
/// What was observed, and what the broken operation made of it.
const GIVEN: u64 = 77;
const WRONG: u64 = 78;

/// Gives back what was observed, and something more if it is broken.
struct Given(u64);
impl Operations for Given {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0) + self.0)
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
struct Desk {
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bytes>>,
}
impl Desk {
    fn open(file: &Path) -> Self {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bytes, ROOMY).unwrap()),
            repo,
        }
    }
    fn graph(&self) -> Graph<'_> {
        let head = self.repo.head("main").unwrap().unwrap();
        Graph::open(&self.store, head).unwrap()
    }
    fn session(&self, broken: u64) -> Session<Given> {
        Session::new(Given(broken), &self.graph(), Options::DEFAULT).unwrap()
    }
    fn save(&mut self, name: &str, session: &mut Session<Given>) {
        self.sessions.save(&mut self.repo, name, session).unwrap();
    }
    fn saved(&self, name: &str) -> Session<Given> {
        let (given, options) = (Given(0), Options::DEFAULT);
        let opened = self
            .sessions
            .open(&self.repo, name, given, &self.store, options);
        opened.unwrap().unwrap()
    }
    /// Save a checkpoint and what verifying it gives, or that it was found to be wrong.
    fn verify(&mut self, name: &str, session: &mut Session<Given>, finding: Option<Finding>) {
        self.save(name, session);
        let checkpoint = session.checkpoint(&self.graph(), &Bytes).unwrap();
        let sessions = self.sessions.clone();
        sessions
            .save_checkpoint(&mut self.repo, name, session, &checkpoint)
            .unwrap();
        let log = sessions.log(&self.repo, name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let given = Given(session.operations().0);
        let (options, budget) = (Options::DEFAULT, Budget::UNLIMITED);
        let receipt = log.verify_session(entry, given, &Bytes, &self.store, options, budget);
        let mut receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        receipt.finding = finding;
        assert_eq!(session.admit(&receipt), Ok(true));
        self.save(name, session);
    }
    fn observe(&self, session: &mut Session<Given>, value: u64) {
        session.observe(&self.graph(), [(1, value)]).unwrap();
    }
    /// What a session gets that begins here, knows of all refutations and may look up.
    fn ask(&mut self, name: &str) -> Option<u64> {
        let mut session = self.session(0);
        self.save(name, &mut session);
        let mut session = self.saved(name);
        self.observe(&mut session, GIVEN);
        session.value(0, 1).copied()
    }
    fn shared(&self, file: &Path) -> Vec<Vec<u8>> {
        let db = rusqlite::Connection::open(file).unwrap();
        let mut find = db.prepare("SELECT value FROM knotrail_result").unwrap();
        let all = find.query_map([], |r| r.get(0)).unwrap();
        all.map(Result::unwrap).collect()
    }
}
#[test]
#[ignore = "makes the file"]
fn make() {
    let file = env::var_os("FILE").expect("a file");
    let file = Path::new(&file);
    match env::var("STAGE").as_deref() {
        // The broken operation confirms a checkpoint of its own.
        Ok("1") => {
            let mut repo = Repository::create(file, Durability::System).unwrap();
            let body = Body::new("Given", 1, &[]).unwrap();
            let first = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
            repo.publish("main", &first, &[]).unwrap();
            drop(repo);
            let mut desk = Desk::open(file);
            let mut old = desk.session(WRONG - GIVEN);
            desk.observe(&mut old, GIVEN);
            desk.verify("old", &mut old, None);
        }
        // Another session is found to be wrong. That drops all shared results.
        Ok("2") => {
            let mut desk = Desk::open(file);
            let mut one = desk.session(0);
            desk.observe(&mut one, 5);
            desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
        }
        // The operation is repaired. The old value comes back from the checkpoint.
        Ok("3") => {
            let mut desk = Desk::open(file);
            let mut old = desk.saved("old");
            assert_eq!(old.value(0, 1), Some(&WRONG));
            desk.observe(&mut old, 3);
            desk.save("old", &mut old);
        }
        _ => panic!("STAGE is 1, 2 or 3"),
    }
    let db = rusqlite::Connection::open(file).unwrap();
    let end = "PRAGMA wal_checkpoint(TRUNCATE)";
    db.query_row(end, [], |_| Ok(())).unwrap();
}
#[test]
fn no_save_vouches_for_what_nobody_compared() {
    for saves in 0..3 {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::write(&file, FOREIGN).unwrap();
        let mut desk = Desk::open(&file);
        let wrong = WRONG.to_le_bytes().to_vec();
        assert!(
            desk.shared(&file).contains(&wrong),
            "the file shows nothing"
        );
        // Nothing is saved before this looks it up.
        let mut one = desk.saved("one");
        desk.observe(&mut one, GIVEN);
        assert_eq!(one.value(1, 1), Some(&GIVEN));
        for save in 0..saves {
            let mut session = desk.session(0);
            desk.observe(&mut session, 9 + save);
            desk.save(&format!("saved {save}"), &mut session);
            assert!(!desk.shared(&file).contains(&wrong), "{save} of {saves}");
        }
        assert_eq!(desk.ask("asks"), Some(GIVEN), "after {saves}");
        assert_eq!(desk.ask("asks again"), Some(GIVEN), "after {saves}");
    }
}
