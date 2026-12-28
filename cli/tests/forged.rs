//! An audit does more than read: a history whose bytes are all sound, but whose
//! changes do not lead from one graph to the next, is refused.
use knotrail::{
    ordered2::{commit, Body, Durability, EdgeDecl, Edit, Graph, Repository, Store, Verify},
    pin, Pin,
};
use std::{fs, path::Path, process::Command};

#[path = "../../tests/stored/seal.rs"]
mod seal;

const MAIN: &str = "main";
const SIDE: &str = "side";

/// A segment of two objects.
fn seal(objects: [Vec<u8>; 2]) -> (Pin, Vec<u8>) {
    let mut end = 32 + 48 * objects.len();
    let mut entries = objects.each_ref().map(|bytes| {
        let start = end;
        end += bytes.len().next_multiple_of(8);
        (pin(bytes), start as u64, bytes.len() as u64)
    });
    entries.sort();
    let mut out = b"KTSEG003".to_vec();
    for word in [entries.len() as u64, end as u64, 0] {
        out.extend(word.to_le_bytes());
    }
    for (pin, start, len) in entries {
        out.extend(pin);
        out.extend(start.to_le_bytes());
        out.extend(len.to_le_bytes());
    }
    let id = pin(&out);
    for bytes in objects {
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    (id, out)
}
fn run(home: &Path, args: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail"));
    let out = command.current_dir(home).args(args).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.success(), said)
}
fn audit(home: &Path, args: &[&str]) -> (bool, String) {
    run(home, &[&["audit", "graph.commits"], args].concat())
}
/// A commit without changes, after another one.
fn follow(parent: Pin, state: Pin) -> (Pin, [Vec<u8>; 2]) {
    let nothing = [&b"KTR2X\0\0\0"[..], &0u64.to_le_bytes()].concat();
    let header = [
        &b"KTR2C\0\0\0"[..],
        &1u64.to_le_bytes(),
        &parent,
        &state,
        &pin(&nothing),
    ]
    .concat();
    (pin(&header), [nothing, header])
}
/// Put segments of two objects and the end of a branch into the tables.
fn insert(file: &Path, branch: &str, (tip, commits): (Pin, i64), segments: &[(Pin, Vec<u8>)]) {
    let database = rusqlite::Connection::open(file).unwrap();
    // Far from the parts that the repository made.
    for (part, (id, bytes)) in (1000..).zip(segments) {
        let insert = "INSERT INTO knotrail_part(part,data) VALUES(?1,?2)";
        database.execute(insert, (part, bytes)).unwrap();
        let insert =
            "INSERT INTO knotrail_segment(level,pin,length,objects,part) VALUES(0,?1,?2,2,?3)";
        let row = (id, bytes.len() as i64, part);
        database.execute(insert, row).unwrap();
    }
    let publish = "UPDATE knotrail_head SET tip=?1,commits=?2 WHERE branch=?3";
    assert_eq!(
        database.execute(publish, (tip, commits, branch)).unwrap(),
        1
    );
    seal::seal(&database);
}

#[test]
fn an_audit_refuses_a_change_that_does_not_lead_to_its_graph() {
    let name = format!("knotrail-forged-{}", std::process::id());
    let home = std::env::temp_dir().join(name);
    fs::create_dir(&home).unwrap();
    let file = home.join("graph.commits");
    let mut repository = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let mut next = |parents: &[Pin], id| {
        let edits = [Edit::PutNode(id, Body::new("Op", id, &[]).unwrap())];
        let made = commit(&store, parents, &edits).unwrap();
        repository.publish(MAIN, &made, &[]).unwrap();
        made.admit(&mut store).unwrap()
    };
    let first = next(&[], 1);
    let second = next(&[first], 2);
    repository.branch(SIDE, MAIN).unwrap();
    drop(repository);

    // It continues the second commit, says that nothing changed, and has the
    // graph of the first.
    let state = Graph::open(&store, first).unwrap().state();
    let (forged, objects) = follow(second, state);
    let (id, bytes) = seal(objects);
    store.attach(bytes.clone(), id, Verify::Now).unwrap();
    assert!(Graph::open(&store, forged).unwrap().get(1).is_ok());
    insert(&file, SIDE, (forged, 3), &[(id, bytes)]);

    let hex = knotrail_cli::hex(forged);
    for args in [&["9"][..], &[SIDE, "9"], &[&hex, "9"]] {
        let (is_sound, said) = audit(&home, args);
        assert!(
            !is_sound && said.contains(&hex) && said.contains("does not hold"),
            "{said}"
        );
    }
    // The history before it is sound.
    assert!(audit(&home, &[MAIN, "9"]).0);
    fs::remove_dir_all(&home).unwrap();
}
/// Every object has the digest that names it, and the rows lead to a reader that
/// the index of readers does not have.
#[test]
fn verify_builds_the_graph_again_and_not_only_reads_it() {
    const STATE: &[u8] = b"KTR2S\0\0\0";
    /// After the roots of the occurrences and of the rows.
    const READERS: std::ops::Range<usize> = 8 + 2 * 32..8 + 3 * 32;
    let name = format!("knotrail-forged-index-{}", std::process::id());
    let home = std::env::temp_dir().join(name);
    fs::create_dir(&home).unwrap();
    let file = home.join("graph.commits");
    let mut repository = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let body = || Body::new("Op", 1, &[]).unwrap();
    let edge = EdgeDecl {
        id: 1,
        target: 1,
        port: 0,
        weight: 1.0,
        body: body(),
    };
    let mut next = |parents: &[Pin], edit| {
        let made = commit(&store, parents, &[edit]).unwrap();
        repository.publish(MAIN, &made, &[]).unwrap();
        let bytes = made.segment().bytes();
        let start = bytes.windows(8).position(|b| b == STATE).unwrap();
        let state = bytes[start..start + 8 + 4 * 32].to_vec();
        (made.admit(&mut store).unwrap(), state)
    };
    let (first, without) = next(&[], Edit::PutNode(1, body()));
    let (second, mut state) = next(&[first], Edit::InsertEdge(1, 0, edge));
    drop(repository);
    let verify = |commit| {
        run(
            &home,
            &["verify", "graph.commits", &knotrail_cli::hex(commit)],
        )
    };
    assert!(verify(second).0);

    state[READERS].copy_from_slice(&without[READERS]);
    let (forged, [nothing, header]) = follow(second, pin(&state));
    let sealed = [seal([state, header]), seal([nothing, vec![]])];
    insert(&file, MAIN, (forged, 3), &sealed);
    assert!(run(&home, &["inspect", "graph.commits", MAIN]).0);
    let (is_sound, said) = verify(forged);
    assert!(!is_sound && said.contains("does not hold"), "{said}");
    fs::remove_dir_all(&home).unwrap();
}
