//! An audit does more than read: a history whose bytes are all sound, but whose
//! changes do not lead from one graph to the next, is refused.
use knotrail::{
    ordered2::{commit, Body, Durability, Edit, Graph, Repository, Store, Verify},
    pin, Pin,
};
use std::{fs, path::Path, process::Command};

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
fn audit(home: &Path, args: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail"));
    let command = command.current_dir(home).args(["audit", "graph.commits"]);
    let out = command.args(args).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.success(), said)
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
    let nothing = [&b"KTR2X\0\0\0"[..], &0u64.to_le_bytes()].concat();
    let header = [
        &b"KTR2C\0\0\0"[..],
        &1u64.to_le_bytes(),
        &second,
        &state,
        &pin(&nothing),
    ]
    .concat();
    let forged = pin(&header);
    let (id, bytes) = seal([nothing, header]);
    store.attach(bytes.clone(), id, Verify::Now).unwrap();
    assert!(Graph::open(&store, forged).unwrap().get(1).is_ok());
    let database = rusqlite::Connection::open(&file).unwrap();
    let part = "INSERT INTO knotrail_part(part,data) VALUES(1000,?1)";
    database.execute(part, [&bytes]).unwrap();
    let insert =
        "INSERT INTO knotrail_segment(level,pin,length,objects,part) VALUES(0,?1,?2,2,1000)";
    database.execute(insert, (id, bytes.len() as i64)).unwrap();
    let publish = "UPDATE knotrail_head SET tip=?1,commits=3 WHERE branch=?2";
    database.execute(publish, (forged, SIDE)).unwrap();
    drop(database);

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
