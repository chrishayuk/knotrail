#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Saving a session step by step against saving it at once.
use knotrail::{
    compute::{Archive, Call, Codec, Evolution, Evolve, Limits, Operations, Session, Written},
    ordered2::{commit, Body, EdgeDecl, Edit, Failure, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Error, Id, Pin},
};
use rusqlite::{types::Value, Connection};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{self, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

const NAME: &str = "main";
const OTHER: &str = "other";
const ROOMY: u64 = 1 << 20;
const NODES: Id = 4;
const YESTERDAY: &str = "YESTERDAY";
const LIMITS: Limits = Limits {
    operations: 10_000,
    workers: 1,
    remembered: 1 << 16,
};

/// Adds what is observed to its inputs. Refuses an unlucky number.
struct Sums;
const UNLUCKY: u64 = 13;
/// Makes it panic.
const BROKEN: u64 = 666;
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
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
struct File(PathBuf);
impl File {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-archive-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn open(&self, room: u64) -> Arc<Archive<Bytes>> {
        Arc::new(self.open_plain(room))
    }
    fn open_plain(&self, room: u64) -> Archive<Bytes> {
        Archive::open(&self.0.join("archive"), Bytes, room).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(self.0.join("archive")).unwrap()
    }
    fn run(&self, sql: &str) -> usize {
        self.db().execute(sql, []).unwrap()
    }
    fn rows(&self, sql: &str) -> Vec<Vec<Value>> {
        let db = self.db();
        let mut statement = db.prepare(sql).unwrap();
        let columns = statement.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
        let rows = statement.query_map([], row).unwrap();
        rows.map(Result::unwrap).collect()
    }
    /// All that makes up the session, byte for byte.
    fn evidence(&self) -> [Vec<Vec<Value>>; 2] {
        [
            self.rows("SELECT * FROM compute_session WHERE name='main'"),
            self.rows("SELECT * FROM compute_tick WHERE name='main' ORDER BY tick"),
        ]
    }
    fn causes(&self) -> Vec<Vec<Value>> {
        self.rows("SELECT cause,digest,value FROM compute_result ORDER BY cause")
    }
}
impl Drop for File {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Everybody adds up the ones before and what it was itself yesterday.
fn graph(store: &mut Store<'_>) -> Pin {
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
fn resume(archive: &Arc<Archive<Bytes>>, store: &Store<'_>) -> Session<Sums> {
    let resumed = archive.resume(NAME, Sums, store, LIMITS);
    resumed.unwrap().unwrap()
}
/// Causes of all results that hold.
fn live(s: &Session<Sums>) -> Vec<Value> {
    let places = (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |n| (t, n)));
    let causes = places.map(|(t, n)| s.cause(t, n).unwrap());
    causes.map(|cause| Value::Blob(cause.to_vec())).collect()
}
struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % below
    }
}

#[test]
fn saving_step_by_step_gives_the_same_file_as_saving_at_once() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut refused, mut interrupted) = (0, 0);
    for seed in 0..10 {
        let mut r = Random(seed);
        let file = File::new();
        let mut archive = file.open(ROOMY);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        for _ in 0..30 {
            for _ in 0..r.next(4) {
                let (node, value) = (1 + r.next(NODES), r.next(UNLUCKY + 1));
                let tick = r.next(s.ticks().max(1));
                let outcome = match r.next(8) {
                    0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                    1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                    2 if s.ticks() > 0 => {
                        s.release(&g, tick).unwrap();
                        s.settle(&g)
                    }
                    // Fails if nothing was observed there.
                    3 if s.ticks() > 0 => {
                        _ = s.withdraw(&g, tick, node);
                        continue;
                    }
                    _ => s.observe(&g, [(node, value)]),
                };
                refused += usize::from(outcome.is_err());
            }
            match r.next(8) {
                // Somebody else saves there.
                0 => {
                    let mut stranger = Session::new(Sums, &g, LIMITS).unwrap();
                    (0..3).for_each(|n| _ = stranger.observe(&g, [(1, n)]).unwrap());
                    archive.save(NAME, &stranger).unwrap();
                    interrupted += 1;
                }
                // Or the same session under another name.
                1 => archive.save(OTHER, &s).unwrap(),
                2 => {
                    archive.save(NAME, &s).unwrap();
                    archive = file.open(ROOMY);
                    s = resume(&archive, &store);
                    s.settle(&g).unwrap();
                    assert_eq!(s.spent().physical.operations, 0);
                    s.set_evaluation(Default::default());
                }
                _ => {}
            }
            archive.save(NAME, &s).unwrap();
            let whole = File::new();
            whole.open(ROOMY).save(NAME, &s).unwrap();
            assert_eq!(file.evidence(), whole.evidence());
            let held = file.causes();
            let live = live(&s);
            assert!(live
                .iter()
                .all(|cause| held.iter().any(|row| row[0] == *cause)));
            let sum = file.rows("SELECT sum(length(value)) FROM compute_result");
            let bytes = Value::Integer(archive.held().unwrap() as i64);
            assert!(sum[0][0] == bytes || held.is_empty());
        }
    }
    assert!(refused > 8 && interrupted > 20, "{refused} {interrupted}");
}

#[test]
fn a_later_save_writes_only_what_is_new() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    (0..50).for_each(|n| _ = s.observe(&g, [(1, n % UNLUCKY)]).unwrap());
    archive.save(NAME, &s).unwrap();
    // Only writes move these.
    file.run("CREATE TABLE writes(what TEXT) STRICT");
    for (table, event) in [
        ("compute_tick", "INSERT"),
        ("compute_tick", "DELETE"),
        ("compute_result", "INSERT"),
        ("compute_result", "UPDATE"),
    ] {
        file.run(&format!(
            "CREATE TRIGGER {table}_{event} AFTER {event} ON {table}
             BEGIN INSERT INTO writes VALUES('{table} {event}'); END"
        ));
    }
    s.observe(&g, [(1, 5)]).unwrap();
    archive.save(NAME, &s).unwrap();
    let writes = file.rows("SELECT what,count(*) FROM writes GROUP BY what ORDER BY what");
    let text = |what: &str, count| vec![Value::Text(what.into()), Value::Integer(count)];
    let expected = [
        text("compute_result INSERT", NODES as i64),
        text("compute_tick INSERT", 1),
    ];
    assert_eq!(writes, expected);
}

/// A database that notes the size of whatever is written to it.
fn watched(file: &File) {
    file.run("CREATE TABLE sizes(what TEXT, bytes INTEGER) STRICT");
    for (table, column) in [
        ("compute_tick", "observations"),
        ("compute_result", "value"),
        ("compute_session", "evidence"),
    ] {
        for event in ["INSERT", &format!("UPDATE OF {column}")] {
            let name = event.split(' ').next().unwrap();
            file.run(&format!(
                "CREATE TRIGGER size_{table}_{name} AFTER {event} ON {table}
                 BEGIN INSERT INTO sizes VALUES('{table}',length(NEW.{column})); END"
            ));
        }
    }
}
fn sizes(file: &File) -> (u64, u64, u64) {
    let rows = file.rows(
        "SELECT ifnull(sum(what='compute_tick'),0),ifnull(sum(what='compute_result'),0),
         ifnull(sum(bytes),0) FROM sizes",
    );
    let number = |v: &Value| match v {
        Value::Integer(n) => *n as u64,
        other => panic!("{other:?}"),
    };
    let found = (
        number(&rows[0][0]),
        number(&rows[0][1]),
        number(&rows[0][2]),
    );
    file.run("DELETE FROM sizes");
    found
}
#[test]
fn a_save_counts_what_it_writes_and_is_refused_before_it_writes_too_much() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let counted = |w: Written| (w.ticks, w.results, w.bytes);
    let early = |s: &mut Session<Sums>| _ = s.observe(&g, [(1, 1)]).unwrap();
    let late = |s: &mut Session<Sums>| {
        (2..7).for_each(|n| _ = s.observe(&g, [(1, n), (3, n)]).unwrap());
        s.intervene(&g, 1, 2, Some(9)).unwrap();
    };
    let start = |most| {
        let file = File::new();
        let archive = file.open_plain(ROOMY).with_most_written(most);
        watched(&file);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        early(&mut s);
        (file, archive, s)
    };
    let (file, archive, mut s) = start(u64::MAX);
    assert_eq!(archive.written(), Written::default());
    archive.save(NAME, &s).unwrap();
    let first = archive.written();
    assert_eq!(counted(first), sizes(&file));
    late(&mut s);
    archive.save(NAME, &s).unwrap();
    let second = archive.written();
    assert_eq!(counted(second), sizes(&file));
    assert_eq!(second.ticks, 5);
    assert!(second.bytes > first.bytes);
    let expected = (file.evidence(), file.causes());

    // All of them passed once. Each needs its own file, which is slow.
    let near = [first.bytes, second.bytes].map(|bytes| bytes - 1..=bytes);
    let limits = near.into_iter().flatten();
    for most in limits.chain((0..second.bytes).step_by(37)) {
        let (file, archive, mut s) = start(most);
        let is_limit = |r: Result<(), Failure>| matches!(r, Err(Failure::Graph(Error::Limit)));
        if most < first.bytes {
            assert!(is_limit(archive.save(NAME, &s)));
            assert_eq!(
                (sizes(&file), archive.written()),
                ((0, 0, 0), Written::default())
            );
            continue;
        }
        archive.save(NAME, &s).unwrap();
        let before = (file.evidence(), file.causes());
        late(&mut s);
        if most < second.bytes {
            // As often as one likes. Nothing is lost and nothing half written.
            for _ in 0..2 {
                assert!(is_limit(archive.save(NAME, &s)));
                assert_eq!((file.evidence(), file.causes()), before);
                assert_eq!(archive.written(), first);
            }
            continue;
        }
        archive.save(NAME, &s).unwrap();
        assert_eq!((file.evidence(), file.causes()), expected);
    }
}

#[test]
fn what_is_still_held_outlives_what_is_not() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    // Two ticks of results, at eight bytes each.
    let room = 2 * NODES * 8;
    let file = File::new();
    let archive = file.open(room);
    (0..2).for_each(|n| _ = s.observe(&g, [(1, n)]).unwrap());
    archive.save(NAME, &s).unwrap();
    for n in 0..5 {
        // Replaces every result of the last tick, and none of the first.
        s.intervene(&g, 1, 1, Some(100 + n)).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(archive.held().unwrap(), room);
    }
    let mut resumed = resume(&archive, &store);
    resumed.settle(&g).unwrap();
    assert_eq!(resumed.spent().physical.operations, 0);
}

#[test]
fn a_changed_or_missing_tick_is_refused() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    (0..4).for_each(|n| _ = s.observe(&g, [(1, n)]).unwrap());
    for damage in [
        "DELETE FROM compute_tick WHERE tick=3",
        "DELETE FROM compute_tick WHERE tick=0",
        "UPDATE compute_tick SET tick=9 WHERE tick=3",
        "UPDATE compute_tick SET tick=9 WHERE tick=1",
        "UPDATE compute_tick SET observations=(SELECT observations FROM compute_tick WHERE tick=1) WHERE tick=2",
        "INSERT INTO compute_tick SELECT name,4,observations FROM compute_tick WHERE tick=0",
        "UPDATE compute_session SET name='other'",
    ] {
        let file = File::new();
        file.open(ROOMY).save(NAME, &s).unwrap();
        assert!(file.run(damage) > 0);
        let name = if damage.contains(OTHER) { OTHER } else { NAME };
        let resumed = file.open(ROOMY).resume(name, Sums, &store, LIMITS);
        assert!(resumed.is_err(), "{damage}");
    }
}

/// As version 0.4 wrote it.
fn old(name: &str, domain: &str, body: &[u8]) -> Pin {
    let mut bytes = domain.as_bytes().to_vec();
    for field in [name.as_bytes(), body] {
        bytes.extend((field.len() as u64).to_le_bytes());
        bytes.extend(field);
    }
    pin(&bytes)
}
#[test]
fn a_session_saved_by_an_older_version_continues() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Sums, &g, LIMITS).unwrap();
    (0..3).for_each(|n| _ = s.observe(&g, [(1, n), (2, 7)]).unwrap());
    s.intervene(&g, 1, 3, Some(40)).unwrap();
    for withdrawn in [false, true] {
        if withdrawn {
            s.withdraw(&g, 2, 2).unwrap();
        }
        let mut body = tip.to_vec();
        let mut number = |n: u64| body.extend(n.to_le_bytes());
        number(3);
        for n in 0..3 {
            [2, 1, 8, n, 2, 8, 7].into_iter().for_each(&mut number);
        }
        [1, 1, 3, 8, 40].into_iter().for_each(&mut number);
        let domain = match withdrawn {
            true => {
                [1, 2, 2].into_iter().for_each(&mut number);
                "knotrail.compute.evidence.2"
            }
            false => "knotrail.compute.evidence.1",
        };
        let file = File::new();
        let archive = file.open(ROOMY);
        let row = (NAME, old(NAME, domain, &body), &body);
        let insert = "INSERT INTO compute_session VALUES(?1,?2,?3)";
        file.db().execute(insert, row).unwrap();

        let mut resumed = resume(&archive, &store);
        resumed.settle(&g).unwrap();
        for (tick, node) in (0..3).flat_map(|t| (1..=NODES).map(move |n| (t, n))) {
            assert_eq!(resumed.cause(tick, node), s.cause(tick, node));
        }
        // The next save moves it to the new layout.
        archive.save(NAME, &resumed).unwrap();
        assert_eq!(file.evidence()[1].len(), 3);
        assert_eq!(resume(&archive, &store).ticks(), 3);
    }
}

/// Tells a copy of this test where to save until it is killed.
const CHILD: &str = "KNOTRAIL_TEST_ARCHIVE_DIR";
const SAVED: &str = "saved ";
/// Continues with tick after tick, saying so after each save.
fn save_forever(file: &File, store: &Store<'_>, g: &Graph<'_>) -> ! {
    let archive = file.open(ROOMY);
    let mut s = resume(&archive, store);
    s.settle(g).unwrap();
    s.set_evaluation(Default::default());
    loop {
        s.observe(g, [(1, s.ticks() % UNLUCKY)]).unwrap();
        archive.save(NAME, &s).unwrap();
        println!("{SAVED}{}", s.ticks());
    }
}
/// Stops a process, not the power.
#[test]
fn a_killed_process_loses_no_saved_tick() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    if let Some(dir) = env::var_os(CHILD) {
        save_forever(&File(dir.into()), &store, &g);
    }
    let file = File::new();
    let first = Session::new(Sums, &g, LIMITS).unwrap();
    file.open(ROOMY).save(NAME, &first).unwrap();
    let mut saved = 0;
    for round in 0..20 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "a_killed_process_loses_no_saved_tick"])
            .arg("--nocapture")
            .env(CHILD, &file.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let ticks = lines.map_while(Result::ok);
        let mut ticks = ticks.filter_map(|l| l.split_once(SAVED)?.1.parse().ok());
        // However slow the machine is, some saves come first. Then stop it at
        // a moment that has nothing to do with them.
        saved = ticks.nth(round as usize % 3).unwrap();
        thread::sleep(Duration::from_millis(round * 7 % 45));
        child.kill().unwrap();
        saved = ticks.last().unwrap_or(saved);
        child.wait().unwrap();

        let mut resumed = resume(&file.open(ROOMY), &store);
        // The last save can finish just before it is reported.
        assert!((saved..=saved + 1).contains(&resumed.ticks()));
        resumed.settle(&g).unwrap();
        assert_eq!(resumed.spent().physical.operations, 0);
        let mut cold = Session::new(Sums, &g, LIMITS).unwrap();
        for tick in 0..resumed.ticks() {
            cold.observe(&g, [(1, tick % UNLUCKY)]).unwrap();
        }
        assert_eq!(live(&resumed), live(&cold));
        saved = resumed.ticks();
    }
    assert!(saved > 20, "{saved}");
}

fn observed(g: &Graph<'_>, values: impl IntoIterator<Item = u64>) -> Session<Sums> {
    let mut s = Session::new(Sums, g, LIMITS).unwrap();
    let values = values.into_iter();
    values.for_each(|v| _ = s.observe(g, [(1, v)]).unwrap());
    s
}
/// How much runs again after reading the file anew.
fn reruns(file: &File, store: &Store<'_>, g: &Graph<'_>, room: u64) -> u64 {
    let mut resumed = resume(&file.open(room), store);
    resumed.settle(g).unwrap();
    resumed.spent().physical.operations
}
#[test]
fn a_save_brings_back_what_another_save_dropped() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let ours = observed(&g, [1, 2]);

    // Evicted to make room for somebody else.
    let room = 2 * NODES * 8;
    let file = File::new();
    let archive = file.open(room);
    archive.save(NAME, &ours).unwrap();
    archive.save(OTHER, &observed(&g, [7])).unwrap();
    archive.save(NAME, &ours).unwrap();
    assert_eq!(archive.held().unwrap(), room);
    assert_eq!(reruns(&file, &store, &g, room), 0);

    // Dropped because somebody else found it damaged.
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save(NAME, &ours).unwrap();
    file.run("UPDATE compute_result SET value=zeroblob(8) WHERE sequence=1");
    resume(&archive, &store).settle(&g).unwrap();
    assert_eq!(archive.rejected(), 1);
    archive.save(OTHER, &observed(&g, [7])).unwrap();
    archive.save(NAME, &ours).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
/// Shows whatever it was told, however long.
struct Texts;
impl Operations for Texts {
    type Value = Vec<u8>;
    type Error = ();
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn run(&self, call: Call<'_, Vec<u8>>) -> Result<Vec<u8>, ()> {
        Ok(call.observed.cloned().unwrap_or_default())
    }
    fn identity(&self, value: &Vec<u8>) -> Pin {
        pin(value)
    }
}
struct Plain;
impl Codec for Plain {
    type Value = Vec<u8>;
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
#[test]
fn a_result_is_saved_once_there_is_room_for_it() {
    const ROOM: u64 = 100;
    let mut store = Store::new();
    let node = |id| Edit::PutNode(id, Body::new("Text", 1, &[]).unwrap());
    let prepared = commit(&store, &[], &[node(1), node(2)]).unwrap();
    let tip = prepared.admit(&mut store).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    for shorter in [1, 2] {
        let file = File::new();
        let open = || Arc::new(Archive::open(&file.0.join("archive"), Plain, ROOM).unwrap());
        let archive = open();
        let mut s = Session::new(Texts, &g, LIMITS).unwrap();
        s.observe(&g, [(1, vec![1; 60]), (2, vec![2; 60])]).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(archive.held().unwrap(), 60);
        s.intervene(&g, 0, shorter, Some(vec![9])).unwrap();
        archive.save(NAME, &s).unwrap();
        let resumed = open().resume(NAME, Texts, &store, LIMITS);
        let mut resumed = resumed.unwrap().unwrap();
        resumed.settle(&g).unwrap();
        assert_eq!(resumed.spent().physical.operations, 0);
    }
}
#[test]
fn what_was_dropped_for_something_large_comes_back_after_it() {
    let mut store = Store::new();
    let node = |id| Edit::PutNode(id, Body::new("Text", 1, &[]).unwrap());
    let prepared = commit(&store, &[], &[node(1), node(2)]).unwrap();
    let tip = prepared.admit(&mut store).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let open = || Arc::new(Archive::open(&file.0.join("archive"), Plain, 100).unwrap());
    let archive = open();
    let mut s = Session::new(Texts, &g, LIMITS).unwrap();
    s.observe(&g, [(1, vec![1; 40]), (2, vec![2; 40])]).unwrap();
    archive.save(NAME, &s).unwrap();
    s.observe(&g, [(1, vec![3; 60])]).unwrap();
    archive.save(NAME, &s).unwrap();
    assert_eq!(archive.held().unwrap(), 100);
    s.intervene(&g, 1, 1, Some(vec![9])).unwrap();
    archive.save(NAME, &s).unwrap();
    assert_eq!(archive.held().unwrap(), 81);
    let mut resumed = open().resume(NAME, Texts, &store, LIMITS).unwrap().unwrap();
    resumed.settle(&g).unwrap();
    assert_eq!(resumed.spent().physical.operations, 0);
}
/// The file says that a result was used at the end of time.
#[test]
fn a_damaged_order_of_use_starts_anew() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, [1])).unwrap();
    file.run("UPDATE compute_result SET used=9223372036854775807");
    let s = observed(&g, [1, 2]);
    file.open(ROOMY).save(NAME, &s).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
#[test]
fn a_failed_save_does_not_forget_known_damage() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save(NAME, &observed(&g, [1, 2])).unwrap();
    file.run("UPDATE compute_result SET value=zeroblob(8) WHERE sequence=1");
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    file.run(
        "CREATE TRIGGER full BEFORE INSERT ON compute_result BEGIN SELECT RAISE(ABORT,'full'); END",
    );
    assert!(archive.save(NAME, &s).is_err());
    file.run("DROP TRIGGER full");
    archive.save(NAME, &s).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
#[test]
fn a_session_in_memory_repairs_lost_and_added_ticks() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    for damage in [
        "DELETE FROM compute_tick WHERE tick=1",
        "UPDATE compute_tick SET tick=9 WHERE tick=2",
        "INSERT INTO compute_tick SELECT name,3,observations FROM compute_tick WHERE tick=0",
    ] {
        let file = File::new();
        let archive = file.open(ROOMY);
        let mut s = observed(&g, [1, 2, 3]);
        archive.save(NAME, &s).unwrap();
        file.run(damage);
        s.observe(&g, [(1, 5)]).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(live(&s).len(), 4 * NODES as usize);
        assert_eq!(reruns(&file, &store, &g, ROOMY), 0, "{damage}");
    }
}
/// The same after a restart, when the damage comes before the first save, and
/// when the archive itself saved something else since.
#[test]
fn damage_is_noticed_whatever_was_saved_or_read_before() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    for is_resumed in [false, true] {
        for saves_between in 0..3 {
            let file = File::new();
            let archive = file.open(ROOMY);
            let mut s = observed(&g, [1, 2, 3]);
            archive.save(NAME, &s).unwrap();
            if is_resumed {
                s = resume(&archive, &store);
                s.settle(&g).unwrap();
                s.set_evaluation(Default::default());
            }
            let mut other = observed(&g, [7]);
            let mut save_other = || {
                other.observe(&g, [(2, 8)]).unwrap();
                archive.save(OTHER, &other).unwrap();
            };
            (0..saves_between).for_each(|_| save_other());
            file.run("DELETE FROM compute_tick WHERE tick=1 AND name='main'");
            (0..saves_between).for_each(|_| save_other());
            s.observe(&g, [(1, 5)]).unwrap();
            archive.save(NAME, &s).unwrap();
            assert_eq!(archive.written().ticks, 4);
            assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
            // Nobody else wrote since, so the next one adds a tick and no more.
            s.observe(&g, [(1, 6)]).unwrap();
            archive.save(NAME, &s).unwrap();
            assert_eq!(archive.written().ticks, 1);
        }
    }
}
#[test]
fn an_evolution_is_not_saved_as_a_session() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let mut e = Evolution::new(Sums, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    e.observe(&mut store, [(1, 4)]).unwrap();
    let archive = File::new().open(ROOMY);
    assert!(archive.save(NAME, e.session()).is_err());
    archive.save_evolution(NAME, &e).unwrap();
}
/// Run something that breaks on purpose.
fn broken(run: impl FnOnce()) {
    let run = std::panic::AssertUnwindSafe(run);
    assert!(std::panic::catch_unwind(run).is_err());
}
#[test]
fn a_panic_leaves_a_session_and_an_evolution_as_they_were() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let mut e = Evolution::new(Sums, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    (0..3).for_each(|v| _ = e.observe(&mut store, [(1, v)]).unwrap());
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save_evolution(NAME, &e).unwrap();
    let before = (file.evidence(), live(e.session()));
    broken(|| _ = e.observe(&mut store, [(2, BROKEN)]));
    e.settle(&store).unwrap();
    archive.save_evolution(NAME, &e).unwrap();
    assert!((file.evidence(), live(e.session())) == before);

    let g = Graph::open(&store, tip).unwrap();
    let mut s = observed(&g, [1, 2]);
    let before = live(&s);
    broken(|| _ = s.observe(&g, [(2, BROKEN)]));
    assert_eq!((s.ticks(), live(&s)), (2, before));
    s.observe(&g, [(2, 5)]).unwrap();
    let mut cold = observed(&g, [1, 2]);
    cold.observe(&g, [(2, 5)]).unwrap();
    assert_eq!(live(&s), live(&cold));
}
/// Below, at and beyond what the archive can hold. One more tick costs one
/// tick, however much was saved before.
#[test]
fn a_full_archive_still_writes_only_what_is_new() {
    const TICKS: u64 = 200;
    const RESULT: u64 = 8;
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let all = TICKS * NODES * RESULT;
    for room in [ROOMY, all + 64, all, all - 8, all / 4, NODES * RESULT, 8, 0] {
        let s = observed(&g, (0..TICKS).map(|n| 1000 + n));
        let file = File::new();
        let archive = file.open(room);
        archive.save(NAME, &s).unwrap();
        assert!(archive.written().results * RESULT <= room);
        assert_eq!(archive.held().unwrap(), room.min(all));
        // Another process reads all of it back and says nothing new.
        let limited = Arc::new(file.open_plain(room).with_most_written(400));
        let mut back = resume(&limited, &store);
        back.settle(&g).unwrap();
        limited.save(NAME, &back).unwrap();
        assert_eq!(limited.written().results, 0, "{room}");
        back.set_evaluation(Default::default());
        for n in 0..3 {
            back.observe(&g, [(1, 5000 + n)]).unwrap();
            limited.save(NAME, &back).unwrap();
            let written = limited.written();
            let new = NODES.min(room / RESULT);
            assert_eq!((written.ticks, written.results), (1, new), "{room}");
        }
        assert_eq!(archive.held().unwrap(), room.min(all + 3 * NODES * RESULT));
    }
}
/// What a correction replaced goes before anything that still holds, and before
/// what others hold.
#[test]
fn superseded_results_go_first() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    // Three ticks, of which one belongs to somebody else.
    let archive = file.open(3 * NODES * 8);
    let other = observed(&g, [7]);
    archive.save(OTHER, &other).unwrap();
    let mut s = observed(&g, [1, 2]);
    archive.save(NAME, &s).unwrap();
    s.intervene(&g, 1, 1, Some(9)).unwrap();
    archive.save(NAME, &s).unwrap();
    let held: Vec<Value> = file
        .causes()
        .into_iter()
        .map(|row| row[0].clone())
        .collect();
    for cause in live(&other).iter().chain(&live(&s)) {
        assert!(held.contains(cause));
    }
}
/// Two sessions that often have the same causes. What one replaced can still
/// hold in the other, which then has to write it again.
#[test]
fn sessions_that_share_results_get_all_of_theirs_if_they_fit() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut full, mut fits) = (0, 0);
    for seed in 0..60 {
        let mut r = Random(seed);
        let room = [64, 96, 128][seed as usize % 3];
        let file = File::new();
        let archive = file.open(room);
        let mut sessions = [NAME, OTHER].map(|name| (name, observed(&g, [1, 2])));
        for _ in 0..40 {
            let (name, s) = &mut sessions[r.next(2) as usize];
            for _ in 0..r.next(3) {
                let (tick, node) = (r.next(s.ticks()), 1 + r.next(NODES));
                let value = [None, Some(1), Some(2)][r.next(3) as usize];
                s.intervene(&g, tick, node, value).unwrap();
            }
            archive.save(name, s).unwrap();
            let mine = live(s);
            let mut all: Vec<_> = sessions.iter().flat_map(|(_, s)| live(s)).collect();
            all.sort_by_key(|cause| format!("{cause:?}"));
            all.dedup();
            if all.len() as u64 * 8 > room {
                full += 1;
                continue;
            }
            fits += 1;
            let held: Vec<Value> = file.causes().into_iter().map(|r| r[0].clone()).collect();
            for cause in &mine {
                assert!(held.contains(cause), "seed {seed}, room {room}");
            }
        }
    }
    assert!(full > 200 && fits > 200, "{full} {fits}");
}
/// Whatever fits is there, and the rest changes how much runs and nothing else.
#[test]
fn an_archive_of_any_size_holds_what_fits() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut full, mut fits) = (0, 0);
    for seed in 0..30 {
        let mut r = Random(seed);
        let room = [0, 40, 96, 200, 400, ROOMY][seed as usize % 6];
        let file = File::new();
        let mut archive = file.open(room);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        for _ in 0..40 {
            for _ in 0..r.next(3) {
                let (node, value) = (1 + r.next(NODES), r.next(UNLUCKY + 1));
                let tick = r.next(s.ticks().max(1));
                _ = match r.next(5) {
                    0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                    1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                    _ => s.observe(&g, [(node, value)]),
                };
            }
            if r.next(10) == 0 {
                archive.save(NAME, &s).unwrap();
                archive = file.open(room);
                s = resume(&archive, &store);
                s.settle(&g).unwrap();
                s.set_evaluation(Default::default());
            }
            archive.save(NAME, &s).unwrap();
            let bytes = archive.held().unwrap();
            assert!(bytes <= room);
            let live: std::collections::BTreeSet<_> =
                live(&s).into_iter().map(|c| format!("{c:?}")).collect();
            let held = file.causes().into_iter().map(|row| format!("{:?}", row[0]));
            let missing = live.len() - held.filter(|cause| live.contains(cause)).count();
            match live.len() as u64 * 8 <= room {
                true => {
                    assert_eq!(missing, 0, "seed {seed}, {} live, room {room}", live.len());
                    fits += 1;
                }
                false => {
                    // Nothing else is kept in its place.
                    assert_eq!((live.len() - missing) as u64, room / 8, "seed {seed}");
                    full += 1;
                }
            }
            let mut again = resume(&file.open(room), &store);
            again.settle(&g).unwrap();
            assert_eq!(self::live(&again), self::live(&s));
        }
    }
    assert!(full > 200 && fits > 200, "{full} {fits}");
}
