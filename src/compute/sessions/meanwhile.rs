//! A session is saved while somebody else compacts the repository.
use super::Sessions;
use crate::{
    compute::{log::tables, Call, Codec, Operations, Options, Session},
    ordered2::{commit, Body, Durability, Edit, Failure, Graph, Repository, Store, Verify},
    pin, Error, Pin,
};
use rusqlite::Connection;
use std::{env, fs, process, sync::Arc};

struct Given;
impl Operations for Given {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0))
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
fn put(id: u64) -> Edit {
    Edit::PutNode(id, Body::new("Given", id, &[]).unwrap())
}
fn named(db: &Connection) -> Result<Vec<Pin>, Failure> {
    tables::named(db).map_err(|_| Error::Invalid.into())
}
/// The session follows a commit that is in the repository but that nothing named
/// when the compaction began. The save finds it there and does not write it again,
/// so the compaction must not drop it.
#[test]
#[ignore = "fails until a compaction reads its roots again before it drops anything"]
fn a_session_that_was_saved_during_a_compaction_is_whole_after_it() {
    let dir = env::temp_dir().join(format!("knotrail-meanwhile-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let learned = commit(&store, &[first], &[put(2)]).unwrap();
    let orphan = |_: &rusqlite::Transaction<'_>| Ok::<_, Failure>(());
    repo.save_with(&[&learned], &[], None, orphan).unwrap();
    let learned = learned.admit(&mut store).unwrap();

    let mut other = Repository::open(&file, Durability::System).unwrap();
    let sessions = Arc::new(Sessions::of(&mut other, Bytes, 1 << 20).unwrap());
    let graph = Graph::open(&store, learned).unwrap();
    let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, [(1, 5), (2, 6)]).unwrap();
    let mut is_saved = false;
    let compacted = repo.compact_with(&store, 9, |db| {
        let roots = named(db)?;
        if !is_saved {
            sessions.save(&mut other, "late", &mut session).unwrap();
            is_saved = true;
        }
        Ok(roots)
    });
    // It may see this and give up, but then it has dropped nothing.
    let is_fine = matches!(&compacted, Ok(_) | Err(Failure::Graph(Error::Stale)));
    assert!(is_fine, "{compacted:?}");
    for _ in 0..2 {
        let fresh = other.load(Verify::Now).unwrap();
        other.check_heads(&fresh, 9).unwrap();
        let again = sessions.open(&other, "late", Given, &fresh, Options::DEFAULT);
        let again = again.unwrap().unwrap();
        assert_eq!((again.value(0, 1), again.value(0, 2)), (Some(&5), Some(&6)));
        assert_eq!(again.revision(), learned);
        // The next one keeps it as well.
        repo.compact(&fresh, &[], 9).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}
