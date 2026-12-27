#![cfg(feature = "snapshot")]
use knotrail::{pin, snapshot::*, visit, Error, Pin};
fn bytes(parent: Pin, target: u64) -> Vec<u8> {
    let n = |id| Node {
        id,
        label: "Device",
        value: -5,
        origin: id + 30,
    };
    let e = |target| Edge {
        target,
        role: "SUPPLIES",
        weight: 0.5,
        port: 2,
        origin: 10,
    };
    encode(
        &[(n(1), &[e(5), e(target)]), (n(5), &[e(9)]), (n(9), &[])],
        parent,
        4096,
    )
    .unwrap()
}
fn run(data: &[u8], root: Pin) -> Vec<(u64, usize, Option<u64>, u64)> {
    let view = Snapshot::open(data, root, 4096).unwrap();
    let mut out = vec![];
    visit(
        &[1],
        Some(0.5),
        |id| view.row(id),
        |u| u.edge.target,
        |_, a, b, w| {
            out.push((a.edge.target, a.slot, b.map(|x| x.edge.target), w.to_bits()));
            Ok(())
        },
    )
    .unwrap();
    out
}
#[test]
fn deterministic_round_trip_and_order() {
    let first = bytes([0; 32], 5);
    let root = pin(&first);
    assert_eq!(first, bytes([0; 32], 5));
    let view = Snapshot::open(&first, root, first.len()).unwrap();
    assert!(matches!(
        Snapshot::open(&first, root, first.len() - 1),
        Err(Error::Limit)
    ));
    assert_eq!(view.counts(), (3, 3));
    assert_eq!(view.get(9).unwrap().value, -5);
    assert!(view.row(2).is_err());
    assert_eq!(
        view.incoming(5)
            .unwrap()
            .map(|u| u.slot)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    let a = run(&first, root);
    let next = bytes(root, 9);
    let b = run(&next, pin(&next));
    assert_eq!(a.len(), 4);
    assert_eq!(b.len(), 3);
    assert_eq!(a[..2], b[..2]);
    assert_eq!(b[2].0, 9);
    assert_eq!(run(&first, root), a);
}
#[test]
fn truncation_resealed_offsets_and_repeated_reverse_slot_refuse() {
    let data = bytes([0; 32], 5);
    for i in 0..data.len() {
        let mut bad = data.clone();
        bad[i] ^= 1;
        assert!(Snapshot::open(&bad, pin(&data), 4096).is_err());
        assert!(Snapshot::open(&data[..i], pin(&data[..i]), 4096).is_err());
    }
    let mut bad = data.clone();
    // Three IDs, three offset tables and three forward pairs.
    let r = 64 + 24 + 48 + 24;
    bad.copy_within(r..r + 8, r + 8);
    assert!(Snapshot::open(&bad, pin(&bad), 4096).is_err());
    for i in (88..136).step_by(4) {
        let mut bad = data.clone();
        bad[i..i + 4].fill(255);
        assert!(Snapshot::open(&bad, pin(&bad), 4096).is_err());
    }
    let mut bad = data.clone();
    bad[24] ^= 4;
    assert!(matches!(
        Snapshot::open(&bad, pin(&bad), 4096),
        Err(Error::Unsupported)
    ));
}
#[test]
fn digest_matches_published_vectors() {
    // FIPS 180-4 examples, independent of this crate's encoder.
    let hex = |b: &[u8]| {
        pin(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect::<String>()
    };
    assert_eq!(
        hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        hex(&vec![b'a'; 1_000_000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}
#[test]
fn identify_admits_exactly_what_open_admits() {
    let data = bytes([0; 32], 5);
    let a = Snapshot::identify(&data, data.len()).unwrap();
    assert_eq!(a.root(), pin(&data));
    assert!(matches!(
        Snapshot::identify(&data, data.len() - 1),
        Err(Error::Limit)
    ));
    // Every single-bit change and truncation gets the verdict that open gives
    // to the same resealed bytes. A mutation never keeps the original root.
    for i in 0..data.len() {
        for bit in 0..8 {
            let mut bad = data.clone();
            bad[i] ^= 1 << bit;
            let direct = Snapshot::open(&bad, pin(&bad), 4096).map(|s| s.root());
            assert_eq!(Snapshot::identify(&bad, 4096).map(|s| s.root()), direct);
            assert_ne!(direct, Ok(a.root()));
            assert!(matches!(
                Snapshot::open(&bad, a.root(), 4096),
                Err(Error::Stale)
            ));
        }
        assert!(Snapshot::identify(&data[..i], 4096).is_err());
    }
}
#[cfg(feature = "sqlite")]
#[test]
fn pinned_readers_restart_and_history_corruption() {
    use knotrail::journal::Journal;
    let dir = std::env::temp_dir().join(format!("graph-snapshot-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let db = dir.join("store");
    let open = || Journal::open(&db, 4096).unwrap();
    let mut a = open();
    let mut b = open();
    let first = bytes([0; 32], 5);
    let root = a.publish([0; 32], &first).unwrap();
    let pinned = b.read(root).unwrap();
    let revised = bytes(root, 9);
    let next = a.publish(root, &revised).unwrap();
    assert!(b.publish(root, &revised).is_err());
    assert_eq!(run(&pinned, root).len(), 4);
    assert_eq!(run(&b.read(next).unwrap(), next).len(), 3);
    drop((a, b));
    let mut db2 = open();
    assert_eq!(db2.audit(next, 2).unwrap(), 2);
    assert!(db2.audit(next, 1).is_err());
    assert_eq!(db2.read(root).unwrap(), first);
    let rollback = bytes(next, 5);
    let back = db2.publish(next, &rollback).unwrap();
    assert_ne!(root, back);
    assert_eq!(run(&db2.read(back).unwrap(), back), run(&first, root));
    let mut c = rusqlite::Connection::open(&db).unwrap();
    {
        let tx = c.transaction().unwrap();
        tx.execute("DELETE FROM qgraph_v1", []).unwrap();
    }
    assert_eq!(db2.audit(back, 3).unwrap(), 3);
    c.execute(
        "UPDATE qgraph_v1 SET data=zeroblob(80) WHERE revision=1",
        [],
    )
    .unwrap();
    assert!(db2.read(back).is_ok());
    assert!(db2.audit(back, 3).is_err());
    c.execute(
        "UPDATE qgraph_v1 SET root=zeroblob(32) WHERE revision=3",
        [],
    )
    .unwrap();
    assert!(db2.head().is_err());
    assert!(db2.publish([0; 32], &first).is_err());
    drop((db2, c));
    std::fs::remove_dir_all(dir).unwrap();
}

// Separate process, real SQLite writer and a hard exit before/after commit.
// This covers process interruption, not device loss or torn sectors.
#[cfg(feature = "sqlite")]
#[test]
fn interrupted_publication() {
    use knotrail::journal::Journal;
    use std::{
        env, fs,
        process::{self, Command},
    };
    if env::args().any(|arg| arg == "--exact") && env::var_os("KNOTRAIL_TEST_CHILD_DIR").is_some() {
        let dir = env::var_os("KNOTRAIL_TEST_CHILD_DIR").unwrap();
        let file = std::path::Path::new(&dir).join("journal");
        let mut db = Journal::open(&file, 4096).unwrap();
        let h = db.head().unwrap();
        if env::var_os("KNOTRAIL_TEST_COMMIT").is_some() {
            db.publish(h, &bytes(h, 9)).unwrap();
        } else {
            let c = rusqlite::Connection::open(&file).unwrap();
            c.execute_batch("BEGIN IMMEDIATE; UPDATE qgraph_v1 SET data=zeroblob(500000);")
                .unwrap();
        }
        process::exit(42)
    }
    let dir = env::temp_dir().join(format!("knotrail-interrupted-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let open = || Journal::open(&dir.join("journal"), 4096).unwrap();
    let h = open().publish([0; 32], &bytes([0; 32], 5)).unwrap();
    for commit in [false, true] {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "interrupted_publication"])
            .env_clear()
            .env("KNOTRAIL_TEST_CHILD_DIR", &dir);
        if commit {
            command.env("KNOTRAIL_TEST_COMMIT", "yes");
        }
        assert_eq!(command.status().unwrap().code(), Some(42));
        let expected = if commit { pin(&bytes(h, 9)) } else { h };
        assert_eq!(open().audit(expected, 2).unwrap(), 1 + usize::from(commit));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn resealed_typed_corruption_and_signed_zero() {
    let mut data = bytes([0; 32], 5);
    let body = 64 + 24 + 48 + 48;
    for (at, word) in [
        (64, 0u64),
        (72, 1),
        (body + 32, 0),
        (body + 48 + 32, 0),
        (body + 48 + 40, f64::INFINITY.to_bits()),
        (body + 48 + 40, f64::NAN.to_bits()),
    ] {
        let mut bad = data.clone();
        bad[at..at + 8].copy_from_slice(&word.to_le_bytes());
        assert!(Snapshot::open(&bad, pin(&bad), 4096).is_err());
    }
    let mut bad = data.clone();
    bad[body + 24] = b'A';
    assert!(Snapshot::open(&bad, pin(&bad), 4096).is_err());
    let at = body + 48 + 40;
    data[at..at + 8].copy_from_slice(&(-0_f64).to_le_bytes());
    let v = Snapshot::open(&data, pin(&data), 4096).unwrap();
    assert_eq!(
        v.row(1)
            .unwrap()
            .uses()
            .next()
            .unwrap()
            .edge
            .weight
            .to_bits(),
        (-0f64).to_bits()
    );
}

#[test]
fn edit_checks_slot_target_budget_and_exact_collateral() {
    let b = bytes([0; 32], 5);
    let g = Snapshot::open(&b, pin(&b), b.len()).unwrap();
    assert_eq!(g.repoint(1, 1, 9, b.len()).unwrap(), bytes(g.root(), 9));
    assert_eq!(g.repoint(1, 1, 9, b.len() - 1), Err(Error::Limit));
    assert_eq!(g.repoint(1, 2, 9, b.len()), Err(Error::Missing));
    assert_eq!(g.repoint(1, 1, 2, b.len()), Err(Error::Missing));
    assert_eq!(g.repoint(1, 1, 5, b.len()), Err(Error::Invalid));
    assert_eq!(g.repoint(2, 1, 5, b.len()), Err(Error::Missing));
}
