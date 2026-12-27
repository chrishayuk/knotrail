//! A small graph, what runs on it and the file that it is saved in. Shared by
//! the tests of archives.
use knotrail::{
    compute::{Archive, Call, Codec, Evolve, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    pin, Id, Pin,
};
use rusqlite::{types::Value, Connection};
use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

pub const NAME: &str = "main";
pub const OTHER: &str = "other";
pub const ROOMY: u64 = 1 << 20;
pub const NODES: Id = 4;
const YESTERDAY: &str = "YESTERDAY";
pub const LIMITS: Options = Options {
    operations: 10_000,
    workers: 1,
    remembered: 1 << 16,
    ..Options::DEFAULT
};

/// Adds what is observed to its inputs. Refuses an unlucky number.
pub struct Sums;
pub const UNLUCKY: u64 = 13;
/// Makes it panic.
pub const BROKEN: u64 = 666;
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let observed = call.observed.copied().unwrap_or(0);
        let inputs = call.inputs.iter().filter_map(|i| i.value());
        match observed {
            UNLUCKY => Err(()),
            BROKEN => panic!("broken on purpose"),
            _ => Ok(inputs.fold(observed, |sum, x| sum.wrapping_mul(3).wrapping_add(*x))),
        }
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
/// The first occurrence takes the last one out of its row.
impl Evolve for Sums {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, _: &u64) -> Vec<Edit> {
        vec![Edit::SetRow(NODES, vec![])]
    }
}
pub struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"u64, little endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
pub struct File(pub PathBuf);
impl File {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-archive-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    pub fn open(&self, room: u64) -> Arc<Archive<Bytes>> {
        Arc::new(self.open_plain(room))
    }
    pub fn open_plain(&self, room: u64) -> Archive<Bytes> {
        Archive::open(&self.0.join("archive"), Bytes, room).unwrap()
    }
    pub fn db(&self) -> Connection {
        Connection::open(self.0.join("archive")).unwrap()
    }
    pub fn run(&self, sql: &str) -> usize {
        self.db().execute(sql, []).unwrap()
    }
    pub fn rows(&self, sql: &str) -> Vec<Vec<Value>> {
        let db = self.db();
        let mut statement = db.prepare(sql).unwrap();
        let columns = statement.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
        let rows = statement.query_map([], row).unwrap();
        rows.map(Result::unwrap).collect()
    }
    pub fn causes(&self) -> Vec<Vec<Value>> {
        self.rows("SELECT cause,digest,value FROM compute_result ORDER BY cause")
    }
}
impl Drop for File {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Everybody adds up the ones before and what it was itself yesterday.
pub fn graph(store: &mut Store<'_>) -> Pin {
    let mut edges = 0;
    let mut edge = |target, label| {
        edges += 1;
        EdgeDecl {
            id: edges,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        }
    };
    let mut edits = vec![];
    for id in 1..=NODES {
        let mut row: Vec<_> = (1..id).map(|before| edge(before, "READS")).collect();
        row.push(edge(id, YESTERDAY));
        let body = Body::new("Sum", 1, &[]).unwrap();
        edits.extend([Edit::PutNode(id, body), Edit::SetRow(id, row)]);
    }
    let prepared = commit(store, &[], &edits).unwrap();
    prepared.admit(store).unwrap()
}
pub fn resume(archive: &Arc<Archive<Bytes>>, store: &Store<'_>) -> Session<Sums> {
    let resumed = archive.resume(NAME, Sums, store, LIMITS);
    resumed.unwrap().unwrap()
}
/// Causes of all results that hold.
pub fn live(s: &Session<Sums>) -> Vec<Value> {
    let places = (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |n| (t, n)));
    let causes = places.map(|(t, n)| s.cause(t, n).unwrap());
    causes.map(|cause| Value::Blob(cause.to_vec())).collect()
}
pub fn observed(g: &Graph<'_>, values: impl IntoIterator<Item = u64>) -> Session<Sums> {
    let mut s = Session::new(Sums, g, LIMITS).unwrap();
    let values = values.into_iter();
    values.for_each(|v| _ = s.observe(g, [(1, v)]).unwrap());
    s
}
/// How much runs again after reading the file anew.
pub fn reruns(file: &File, store: &Store<'_>, g: &Graph<'_>, room: u64) -> u64 {
    let mut resumed = resume(&file.open(room), store);
    resumed.settle(g).unwrap();
    resumed.spent().physical.operations
}
