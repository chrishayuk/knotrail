#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The log of a session in SQLite: what a save adds, who is refused, and what
//! damage is noticed.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;

use knotrail::{
    compute::{
        tables::{self, audit, create, load, look, save, Failed},
        *,
    },
    ordered2::{Edit, Failure, Graph, Store},
    pin, Error, Pin,
};
use learning::{base, body, build, LIMITS};
use logged::{seen, with_a_method, Bits, Pupil, LINEAGE, PROMPT, WAITS};
use random::Random;
use rusqlite::{params, Connection};
use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf, process};

/// A directory of its own, gone at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-log-{name}-{}", process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn database(&self) -> Connection {
        let db = Connection::open(self.0.join("graph.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")
            .unwrap();
        db
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
/// Do something in a transaction that is kept if it succeeds.
fn within<T>(
    db: &mut Connection,
    run: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, Failed>,
) -> Result<T, Failed> {
    let tx = db.transaction()?;
    let done = run(&tx)?;
    tx.commit()?;
    Ok(done)
}
fn keep(db: &mut Connection, name: &str, e: &mut Evolution<Pupil>) {
    let saved = within(db, |tx| {
        save(tx, &LINEAGE, name, &Bits, e.session(), Some("main"))
    });
    e.hand_over(saved.unwrap()).unwrap();
}
fn is_stale(failed: Result<Saved, Failed>) -> bool {
    matches!(failed, Err(Failed::Store(Failure::Graph(Error::Stale))))
}
fn start(store: &mut Store<'_>) -> Evolution<Pupil> {
    let first = build(store, &[], &base(0.0));
    let graph = Graph::open(store, first).unwrap();
    Evolution::new(Pupil::default(), &graph, LIMITS).unwrap()
}
fn remake(log: &Log, store: &mut Store<'_>) -> Evolution<Pupil> {
    let made = log.evolution(Pupil::default(), &Bits, store, LIMITS, Budget::UNLIMITED);
    let mut made = made.unwrap();
    made.settle(store).unwrap();
    made
}
/// Every row of a table as numbers and bytes.
fn rows(db: &Connection, table: &str) -> Vec<(i64, i64, Vec<u8>, Vec<u8>)> {
    let columns = match table {
        "knotrail_log" => "session,number,entry,digest",
        "knotrail_tick" => "session,tick,content,digest",
        "knotrail_checkpoint" => "session,number,content,content",
        _ => "id,format,content,digest",
    };
    let sql = format!("SELECT {columns} FROM {table} ORDER BY 1,2");
    let mut all = db.prepare(&sql).unwrap();
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
    all.query_map([], row)
        .unwrap()
        .map(Result::unwrap)
        .collect()
}
#[test]
fn saves_add_only_entries_and_lost_rows_of_ticks_are_made_again() {
    let (mut lost, mut moved) = (0, 0);
    for seed in 1..=12u64 {
        let dir = Dir::new(&format!("saves-{seed}"));
        let mut db = dir.database();
        within(&mut db, create).unwrap();
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut store = Store::new();
        let other = build(&mut store, &[], &base(0.5));
        let mut e = start(&mut store);
        for _ in 0..40 {
            for _ in 0..r.next(4) {
                let (ticks, value) = (e.session().ticks(), r.number());
                let (tick, node) = (r.next(ticks + 1), 1 + r.next(8));
                _ = match r.next(9) {
                    0..=3 => e.observe(&mut store, [(PROMPT, value), (WAITS, value)]),
                    4 => e.intervene(&mut store, tick, node, Some(value)),
                    5 => e.intervene(&mut store, tick, node, None),
                    6 => e.withdraw(&mut store, tick, PROMPT),
                    7 => e.reinstate(&mut store, tick, PROMPT),
                    _ => e.rebase(&mut store, other),
                };
            }
            let (entries, ticks) = (rows(&db, "knotrail_log"), rows(&db, "knotrail_tick"));
            let unsaved = e.session().unsaved() + usize::from(entries.is_empty());
            let saved = within(&mut db, |tx| {
                save(tx, &LINEAGE, "pupil", &Bits, e.session(), Some("main"))
            });
            // Sometimes the past changes before the save is handed over.
            let is_late = r.next(3) == 0 && e.session().ticks() > 2;
            if is_late {
                let value = Some(r.number());
                e.intervene(&mut store, 0, PROMPT, value).unwrap();
            }
            e.hand_over(saved.unwrap()).unwrap();
            assert_eq!(e.session().unsaved(), usize::from(is_late));
            let now = rows(&db, "knotrail_log");
            assert_eq!(now.len(), entries.len() + unsaved);
            assert_eq!(now[..entries.len()], entries);
            if is_late {
                keep(&mut db, "pupil", &mut e);
            }
            let after = rows(&db, "knotrail_tick");
            moved += ticks.iter().zip(&after).filter(|(a, b)| a != b).count();
            let serving = within(&mut db, |tx| audit(tx, &LINEAGE, "pupil"));
            assert_eq!(serving.unwrap(), Serving::default());
            for tick in 0..e.session().ticks() {
                let row = within(&mut db, |tx| tables::tick(tx, &LINEAGE, "pupil", tick));
                assert_eq!(
                    Some(row.unwrap().unwrap().commit),
                    e.session().revision_at(tick)
                );
            }
            if r.next(4) > 0 {
                continue;
            }
            // Another process goes on, and finds some rows of ticks gone.
            let sql = "DELETE FROM knotrail_tick WHERE tick%3=?1 OR ?1=2";
            let gone = db.execute(sql, [r.next(3) as i64]).unwrap();
            let log = within(&mut db, |tx| load(tx, &LINEAGE, "pupil"))
                .unwrap()
                .unwrap();
            let mut fresh = remake(&log, &mut store);
            assert!(seen(fresh.session()) == seen(e.session()), "seed {seed}");
            if gone > 0 {
                let audited = within(&mut db, |tx| audit(tx, &LINEAGE, "pupil"));
                assert!(matches!(audited, Err(Failed::Tick(_))), "{audited:?}");
                lost += gone;
            }
            keep(&mut db, "pupil", &mut fresh);
            assert_eq!(rows(&db, "knotrail_tick"), after, "seed {seed}");
            let serving = within(&mut db, |tx| audit(tx, &LINEAGE, "pupil"));
            assert_eq!(serving.unwrap(), Serving::default());
            e = fresh;
        }
    }
    assert!(lost > 100 && moved > 100, "{lost} {moved}");
}
#[test]
fn a_save_is_refused_if_somebody_else_saved_since() {
    let dir = Dir::new("stale");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    let mut e = start(&mut store);
    e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
    keep(&mut db, "pupil", &mut e);
    let log = within(&mut db, |tx| load(tx, &LINEAGE, "pupil"))
        .unwrap()
        .unwrap();
    let mut other = remake(&log, &mut store);
    let mut second = dir.database();
    other.observe(&mut store, [(PROMPT, 2.0)]).unwrap();
    keep(&mut second, "pupil", &mut other);
    let before = rows(&db, "knotrail_log");
    e.observe(&mut store, [(PROMPT, 3.0)]).unwrap();
    let mut save_as = |name, e: &Evolution<Pupil>| {
        within(&mut db, |tx| {
            save(tx, &LINEAGE, name, &Bits, e.session(), None)
        })
    };
    assert!(is_stale(save_as("pupil", &e)));
    // Even with nothing new to say.
    let idle = remake(&log, &mut store);
    assert!(is_stale(save_as("pupil", &idle)));
    // What was handed over cannot go under another name, and a new session not
    // under one that is taken.
    assert!(is_stale(save_as("other", &e)));
    assert!(is_stale(save_as("pupil", &start(&mut store))));
    assert_eq!(rows(&db, "knotrail_log"), before);
    // A transaction that is not kept changes nothing.
    {
        let tx = db.transaction().unwrap();
        other.observe(&mut store, [(PROMPT, 4.0)]).unwrap();
        _ = save(&tx, &LINEAGE, "pupil", &Bits, other.session(), None).unwrap();
    }
    assert_eq!(rows(&db, "knotrail_log"), before);
    keep(&mut db, "pupil", &mut other);
    assert_eq!(rows(&db, "knotrail_log").len(), before.len() + 1);
}
#[test]
fn a_session_of_another_lineage_format_or_name_is_refused() {
    let dir = Dir::new("whose");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    let mut e = start(&mut store);
    e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
    keep(&mut db, "pupil", &mut e);
    let looked = within(&mut db, |tx| look(tx, &[1; 32], "pupil"));
    assert!(matches!(looked, Err(Failed::Lineage(LINEAGE))));
    let row = within(&mut db, |tx| look(tx, &LINEAGE, "pupil"))
        .unwrap()
        .unwrap();
    assert_eq!((row.entries, row.ticks), (2, 1));
    assert_eq!(
        (row.branch.as_deref(), row.commit),
        (Some("main"), e.session().revision())
    );
    assert!(within(&mut db, |tx| look(tx, &LINEAGE, "nobody"))
        .unwrap()
        .is_none());
    db.execute("UPDATE knotrail_session SET name='other'", [])
        .unwrap();
    let looked = within(&mut db, |tx| look(tx, &LINEAGE, "other"));
    assert!(matches!(looked, Err(Failed::Session)));
    db.execute("UPDATE knotrail_session SET name='pupil', format=5", [])
        .unwrap();
    let looked = within(&mut db, |tx| look(tx, &LINEAGE, "pupil"));
    assert!(matches!(looked, Err(Failed::Format(5))));
}
#[test]
fn a_save_goes_on_whatever_limit_it_began_and_was_made_again_under() {
    let bounded = Work {
        operations: 10_000,
        ..Work::UNLIMITED
    };
    let none = Work::UNLIMITED;
    for (at, (began, again)) in [(bounded, none), (none, bounded), (bounded, bounded)]
        .into_iter()
        .enumerate()
    {
        let dir = Dir::new(&format!("limit-{at}"));
        let mut db = dir.database();
        within(&mut db, create).unwrap();
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let budget = |logical| Budget {
            logical,
            ..Budget::UNLIMITED
        };
        let options = Options {
            budget: budget(began),
            ..LIMITS
        };
        let mut e = Evolution::new(Pupil::default(), &graph, options).unwrap();
        e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
        keep(&mut db, "pupil", &mut e);
        let log = inspect(&mut db, "pupil").unwrap().unwrap();
        let made = log.evolution(Pupil::default(), &Bits, &mut store, LIMITS, budget(again));
        let mut made = made.unwrap();
        made.observe(&mut store, [(PROMPT, 2.0)]).unwrap();
        keep(&mut db, "pupil", &mut made);
        assert_eq!(
            inspect(&mut db, "pupil").unwrap().unwrap().entries().len(),
            3
        );
    }
}
/// Reads the same bytes and says that it does not.
struct Other;
impl Codec for Other {
    type Value = f64;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        Bits.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Bits.decode(bytes)
    }
}
#[test]
fn a_save_under_another_contract_is_refused_by_name() {
    let dir = Dir::new("contract");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    let mut e = start(&mut store);
    e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
    keep(&mut db, "pupil", &mut e);
    let before = rows(&db, "knotrail_log");
    let tip = Graph::open(&store, e.session().revision()).unwrap();
    // A new session under a name that is taken.
    let new = |version, numerics| {
        let ops = Pupil {
            version,
            numerics,
            ..Pupil::default()
        };
        Evolution::new(ops, &tip, LIMITS).unwrap()
    };
    let is = Pupil::default();
    let refused = [
        (
            within(&mut db, |tx| {
                save(tx, &LINEAGE, "pupil", &Other, e.session(), None)
            }),
            " codec",
        ),
        (
            within(&mut db, |tx| {
                let other = new([8; 32], is.numerics);
                save(tx, &LINEAGE, "pupil", &Bits, other.session(), None)
            }),
            " operations",
        ),
        (
            within(&mut db, |tx| {
                let other = new(is.version, None);
                save(tx, &LINEAGE, "pupil", &Bits, other.session(), None)
            }),
            " numerics",
        ),
    ];
    for (saved, part) in refused {
        let failed = saved.unwrap_err();
        assert!(matches!(failed, Failed::Contract { .. }), "{failed}");
        assert!(
            failed.to_string().ends_with(&format!("contract:{part}")),
            "{failed}"
        );
    }
    assert_eq!(rows(&db, "knotrail_log"), before);
    // The same contract under a taken name is still somebody else.
    let same = new(is.version, is.numerics);
    assert!(is_stale(within(&mut db, |tx| {
        save(tx, &LINEAGE, "pupil", &Bits, same.session(), None)
    })));
}
/// Look, read the log and audit, as somebody would who wants to be sure.
fn inspect(db: &mut Connection, name: &str) -> Result<Option<Log>, Failed> {
    within(db, |tx| {
        look(tx, &LINEAGE, name)?;
        let log = load(tx, &LINEAGE, name)?;
        assert_eq!(audit(tx, &LINEAGE, name)?.lost, []);
        Ok(log)
    })
}
#[test]
fn every_changed_byte_and_every_missing_row_is_noticed() {
    let dir = Dir::new("damage");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    fixture(&mut db, &mut store);
    inspect(&mut db, "pupil").unwrap().unwrap();
    let mut changed = 0;
    for (table, key, blobs) in [
        ("knotrail_session", "format", ["content", "digest"]),
        ("knotrail_log", "number", ["entry", "digest"]),
        ("knotrail_tick", "tick", ["content", "digest"]),
    ] {
        let id = if table == "knotrail_session" {
            "id"
        } else {
            "session"
        };
        for (session, number, content, digest) in rows(&db, table) {
            let place = format!("WHERE {id}={session} AND {key}={number}");
            let name: String = db
                .query_row(
                    "SELECT name FROM knotrail_session WHERE id=?1",
                    [session],
                    |r| r.get(0),
                )
                .unwrap();
            for (column, bytes) in blobs.iter().zip([content, digest]) {
                let put = |db: &Connection, bytes: &[u8]| {
                    let sql = format!("UPDATE {table} SET {column}=?1 {place}");
                    assert_eq!(db.execute(&sql, [bytes]).unwrap(), 1);
                };
                for at in 0..bytes.len() {
                    let mut other = bytes.clone();
                    other[at] ^= 1 << (at % 8);
                    put(&db, &other);
                    assert!(
                        inspect(&mut db, &name).is_err(),
                        "{table} {place} {column} {at}"
                    );
                    changed += 1;
                }
                put(&db, &bytes);
            }
            if table != "knotrail_session" {
                let tx = db.transaction().unwrap();
                tx.execute(&format!("DELETE FROM {table} {place}"), [])
                    .unwrap();
                assert!(audit(&tx, &LINEAGE, &name).is_err(), "{table} {place}");
            }
        }
    }
    assert!(changed > 2000, "{changed}");
    inspect(&mut db, "pupil").unwrap();
}
/// The drive kept an older page: the row is whole, with the right digest, and
/// out of date.
#[test]
fn a_whole_row_from_an_earlier_time_is_noticed_by_the_audit() {
    let dir = Dir::new("older");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    let mut e = start(&mut store);
    for value in [0.0, 0.5, 1.0] {
        e.observe(&mut store, [(PROMPT, value)]).unwrap();
    }
    keep(&mut db, "pupil", &mut e);
    let older = rows(&db, "knotrail_tick");
    let other = build(&mut store, &[], &base(0.5));
    e.rebase(&mut store, other).unwrap();
    keep(&mut db, "pupil", &mut e);
    let (_, tick, content, digest) = &older[1];
    let sql = "UPDATE knotrail_tick SET content=?1,digest=?2 WHERE tick=?3";
    db.execute(sql, params![content, digest, tick]).unwrap();
    assert!(matches!(inspect(&mut db, "pupil"), Err(Failed::Ticks)));
}
#[test]
fn kinds_that_cannot_be_followed_are_refused_by_name() {
    let mut store = Store::new();
    let mut e = start(&mut store);
    e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
    let (log, _) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    let first = &log.entries()[0];
    let read = |kind: u8, content: &[u8]| {
        let head = [&1u64.to_le_bytes()[..], &[kind], &first.commit(), &[0]].concat();
        let bytes = [&head[..], content].concat();
        let digest = pin(&[&b"knotrail.log.4"[..], &first.digest(), &bytes].concat());
        Log::read([(first.as_bytes().to_vec(), first.digest()), (bytes, digest)])
    };
    assert_eq!(
        read(77, &[]).unwrap_err(),
        Unread::Unknown { entry: 1, kind: 77 }
    );
    let cut = Unread::Unsupported {
        entry: 1,
        kind: Kind::Cut,
    };
    assert_eq!(read(12, &[]).unwrap_err(), cut);
    assert_eq!(read(1, &[]).unwrap_err(), Unread::Damaged { entry: 1 });
    // The bytes of a late observation are fixed, but nobody can follow it yet.
    let late = [
        &[0u8; 8][..],
        &2u64.to_le_bytes(),
        &8u64.to_le_bytes(),
        &[0; 8],
    ]
    .concat();
    let log = read(3, &late).unwrap();
    let ops = Pupil::default();
    let made = log.evolution(ops, &Bits, &mut store, LIMITS, Budget::UNLIMITED);
    let kind = Kind::ObserveLate;
    let refused = Unread::Unsupported { entry: 1, kind };
    assert_eq!(made.unwrap_err(), Unmade::Unread(refused));
    // Nor is it left out where somebody asks what was supplied.
    let refused = Unread::Unsupported { entry: 1, kind };
    assert_eq!(log.supplied(2, 8, Supply::Observation), Err(refused));
}
/// Make a checkpoint, keep it with its entry, and verify it if asked to.
fn mark(db: &mut Connection, store: &mut Store<'_>, e: &mut Evolution<Pupil>, is_verified: bool) {
    let checkpoint = e.checkpoint(store, &Bits).unwrap();
    keep(db, "pupil", e);
    within(db, |tx| tables::keep(tx, &LINEAGE, "pupil", &checkpoint)).unwrap();
    if is_verified {
        let log = inspect(db, "pupil").unwrap().unwrap();
        let entry = log.entries().len() as u64 - 1;
        let (ops, budget) = (with_a_method(), Budget::UNLIMITED);
        let receipt = log.verify_evolution(entry, ops, &Bits, store, LIMITS, budget);
        let mut receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        // Without the version of this library, so that the file stays the same.
        receipt.by = "a test".into();
        e.admit(&receipt).unwrap();
        keep(db, "pupil", e);
    }
}
/// Two sessions with every kind of entry that a call makes.
fn fixture(db: &mut Connection, store: &mut Store<'_>) {
    let first = build(store, &[], &base(0.0));
    let graph = Graph::open(store, first).unwrap();
    let mut e = Evolution::new(with_a_method(), &graph, LIMITS).unwrap();
    for value in [0.375, 1.0, 0.75] {
        e.observe(store, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
    }
    keep(db, "pupil", &mut e);
    e.intervene(store, 1, WAITS, Some(2.0)).unwrap();
    e.withdraw(store, 0, PROMPT).unwrap();
    let other = build(store, &[], &base(0.5));
    e.rebase(store, other).unwrap();
    e.observe(store, []).unwrap();
    keep(db, "pupil", &mut e);
    // One that a correction makes void later, one that holds, and one that
    // nobody has verified.
    mark(db, store, &mut e, true);
    e.intervene(store, 3, WAITS, Some(3.0)).unwrap();
    for is_verified in [true, false] {
        e.observe(store, [(PROMPT, 0.625)]).unwrap();
        keep(db, "pupil", &mut e);
        mark(db, store, &mut e, is_verified);
    }

    let first = build(store, &[], &base(0.0));
    let mut s = Session::new(
        Pupil::default(),
        &Graph::open(store, first).unwrap(),
        LIMITS,
    )
    .unwrap();
    let (one, two) = (
        Graph::open(store, first).unwrap(),
        Graph::open(store, other).unwrap(),
    );
    for value in [0.5, -0.0, 2.0] {
        s.observe(&one, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
    }
    // Calls that may do only so much.
    s.change_options(|options| {
        options.budget.logical = Work {
            operations: 100,
            edits: 7,
            ..Work::UNLIMITED
        };
    });
    s.intervene(&one, 0, 5, Some(9.0)).unwrap();
    s.intervene(&one, 0, 5, None).unwrap();
    s.change_options(|options| options.budget = Budget::UNLIMITED);
    s.withdraw(&one, 1, PROMPT).unwrap();
    s.intervene(&one, 1, PROMPT, Some(1.5)).unwrap();
    s.withdraw(&one, 2, WAITS).unwrap();
    s.reinstate(&one, 2, WAITS).unwrap();
    s.revise_from(&two, 2, Some([6; 32])).unwrap();
    s.revise(&one).unwrap();
    s.revise_from(&two, 1, None).unwrap();
    let saved = within(db, |tx| save(tx, &LINEAGE, "plain", &Bits, &s, None));
    s.hand_over(saved.unwrap()).unwrap();
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
/// What the tables say, for a reader that knows nothing of this code.
fn told(db: &mut Connection, name: &str) -> String {
    let log = inspect(db, name).unwrap().unwrap();
    let row = within(db, |tx| look(tx, &LINEAGE, name)).unwrap().unwrap();
    let optional = |pin: Option<Pin>| pin.map_or("-".into(), |pin| hex(&pin));
    let mut out = format!(
        "{name} entries {} ticks {} delay {} branch {} commit {} methods {} refuted {}\n",
        row.entries,
        row.ticks,
        row.delay,
        row.branch.as_deref().unwrap_or("-"),
        hex(&row.commit),
        optional(row.methods),
        row.refuted
    );
    for entry in log.entries() {
        let says = match entry.fact().unwrap() {
            Fact::Begin(Begin {
                lineage,
                subject,
                name,
                contract,
            }) => format!(
                "{} {} {name} {} {} {}",
                hex(&lineage),
                subject as u8,
                hex(&contract.operations),
                hex(&contract.codec),
                optional(contract.numerics)
            ),
            Fact::Observe { tick, values } => {
                let values = values
                    .iter()
                    .map(|(id, value)| format!(" {id}={}", hex(value)));
                format!("{tick}{}", values.collect::<String>())
            }
            Fact::Replace { tick, node, value } => {
                format!("{tick} {node}={}", value.map_or("-".into(), hex))
            }
            Fact::Withdraw { tick, node } | Fact::Reinstate { tick, node } => {
                format!("{tick} {node}")
            }
            Fact::Revise { from, reason } => format!("{from} {}", optional(reason)),
            Fact::Rebase { base } => hex(&base),
            Fact::Checkpoint { checkpoint, ticks } => format!("{} {ticks}", hex(&checkpoint)),
            Fact::Verified(receipt) => {
                assert_eq!(receipt.finding, None);
                let (entry, from, by) = (receipt.entry, receipt.from, receipt.by);
                let methods = optional(receipt.methods);
                format!(
                    "{entry} {} {from} 0 {methods} {by}",
                    hex(&receipt.checkpoint)
                )
            }
            other => panic!("{other:?}"),
        };
        let (number, kind) = (entry.number(), entry.kind() as u8);
        let (commit, digest) = (hex(&entry.commit()), hex(&entry.digest()));
        let limit = entry.limit().map_or("-".into(), |most| {
            let most = [
                most.operations,
                most.reads,
                most.cost,
                most.bytes,
                most.edits,
            ];
            most.map(|most| most.to_string()).join(",")
        });
        writeln!(
            out,
            "{name} entry {number} {kind} {commit} {limit} {digest} {says}"
        )
        .unwrap();
    }
    for (standing, (_, number, bytes, _)) in log
        .standings()
        .unwrap()
        .iter()
        .zip(rows(db, "knotrail_checkpoint"))
    {
        let read = Checkpoint::read(bytes, standing.checkpoint).unwrap();
        let (ticks, results) = (read.ticks(), read.results());
        let flags = [standing.is_void, standing.is_confirmed].map(u8::from);
        writeln!(
            out,
            "{name} checkpoint {number} {ticks} {results} void {} confirmed {}",
            flags[0], flags[1]
        )
        .unwrap();
    }
    for tick in 0..row.ticks {
        let row = within(db, |tx| tables::tick(tx, &LINEAGE, name, tick))
            .unwrap()
            .unwrap();
        write!(
            out,
            "{name} tick {tick} {} {}",
            hex(&row.commit),
            row.observed
        )
        .unwrap();
        for ((id, counts), entry) in &row.corrections {
            write!(out, " {id}/{}={entry}", *counts as u8).unwrap();
        }
        out.push('\n');
    }
    out
}
const PINNED: &str = "tests/data/session-4";

/// Files that say what the format is. Set KNOTRAIL_PIN to write them again.
#[test]
fn the_format_is_the_pinned_one() {
    let dir = Dir::new("pinned");
    let mut db = dir.database();
    within(&mut db, create).unwrap();
    let mut store = Store::new();
    fixture(&mut db, &mut store);
    let now = told(&mut db, "pupil") + &told(&mut db, "plain");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (file, text) = (
        root.join(PINNED).with_extension("db"),
        root.join(PINNED).with_extension("txt"),
    );
    if env::var_os("KNOTRAIL_PIN").is_some() {
        _ = fs::remove_file(&file);
        db.execute_batch("PRAGMA page_size=512;").unwrap();
        db.execute("VACUUM INTO ?1", [file.to_str().unwrap()])
            .unwrap();
        fs::write(&text, &now).unwrap();
    }
    assert_eq!(fs::read_to_string(text).unwrap(), now);
    // The file that an earlier version wrote, not only the same words.
    let copy = dir.0.join("copy.db");
    fs::copy(file, &copy).unwrap();
    let mut pinned = Connection::open(copy).unwrap();
    for table in [
        "knotrail_session",
        "knotrail_log",
        "knotrail_tick",
        "knotrail_checkpoint",
    ] {
        assert_eq!(rows(&pinned, table), rows(&db, table), "{table}");
    }
    let log = inspect(&mut pinned, "pupil").unwrap().unwrap();
    let made = log.evolution(
        with_a_method(),
        &Bits,
        &mut store,
        LIMITS,
        Budget::UNLIMITED,
    );
    assert_eq!(made.unwrap().session().ticks(), 6);
}
/// Prints what each kind of call costs. Run with --ignored --nocapture.
#[test]
#[ignore = "a measurement"]
fn bytes_for_each_call() {
    const CALLS: u64 = 10_000;
    type Step = fn(&mut Evolution<Pupil>, &mut Store<'_>, u64);
    let quiet: Step = |e, s, _| drop(e.observe(s, [(PROMPT, 0.0), (WAITS, 0.0)]).unwrap());
    let learn: Step = |e, s, i| {
        // The learner writes another number each time.
        let value = 0.125 + i as f64 * 1e-9;
        drop(e.observe(s, [(PROMPT, value), (WAITS, 0.0)]).unwrap());
    };
    let replace: Step = |e, s, i| {
        drop(e.intervene(s, i % 100, 3, Some(i as f64)).unwrap());
    };
    for (name, step, batch) in [
        ("observation", quiet, 1),
        ("observation", quiet, 1000),
        ("observation that learns", learn, 1),
        ("observation that learns", learn, 1000),
        ("replacement in the last 100 ticks", replace, 1),
        ("replacement in the last 100 ticks", replace, 1000),
    ] {
        let dir = Dir::new("bytes");
        let mut db = dir.database();
        db.execute_batch("PRAGMA wal_autocheckpoint=0;").unwrap();
        within(&mut db, create).unwrap();
        let mut store = Store::new();
        let mut e = start(&mut store);
        if !name.ends_with("learns") {
            let nobody = [4, 7].map(|id| Edit::PutNode(id, body("Sum", 0.0)));
            let first = e.session().revision();
            let plain = build(&mut store, &[first], &nobody);
            e.rebase(&mut store, plain).unwrap();
        }
        for _ in 0..100 {
            quiet(&mut e, &mut store, 0);
        }
        keep(&mut db, "pupil", &mut e);
        let size = |db: &Connection| {
            db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .unwrap();
            fs::metadata(dir.0.join("graph.db")).unwrap().len()
        };
        let content = |db: &Connection| -> BTreeMap<&str, u64> {
            let sum = |table| {
                let rows = rows(db, table);
                rows.iter().map(|r| (r.2.len() + r.3.len()) as u64).sum()
            };
            ["knotrail_log", "knotrail_tick"]
                .map(|table| (table, sum(table)))
                .into()
        };
        let calls = if name.starts_with("replacement") {
            2000
        } else {
            CALLS
        };
        let (before, held) = (size(&db), content(&db));
        for i in 0..calls {
            step(&mut e, &mut store, i);
            if (i + 1) % batch == 0 {
                keep(&mut db, "pupil", &mut e);
            }
        }
        let ticks = 0..e.session().ticks();
        let graphs: std::collections::BTreeSet<_> =
            ticks.map(|tick| e.session().revision_at(tick)).collect();
        assert_eq!(graphs.len() as u64 > calls, name.ends_with("learns"));
        let written = fs::metadata(dir.0.join("graph.db-wal")).unwrap().len();
        let after = content(&db);
        let each = |bytes: u64| bytes as f64 / calls as f64;
        println!(
            "{name}, {batch} for each save: log {:.0}, ticks {:.0}, file {:.0}, written to the \
             write-ahead log {:.0}",
            each(after["knotrail_log"] - held["knotrail_log"]),
            each(after["knotrail_tick"] - held["knotrail_tick"]),
            each(size(&db) - before),
            each(written),
        );
    }
}

/// The row is whole, and names a commit that no new entry explains.
#[test]
fn a_save_over_a_row_from_an_earlier_time_makes_all_rows_again() {
    let mut tried = 0;
    for value in [0.0, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0] {
        let dir = Dir::new(&format!("over{value}"));
        let mut db = dir.database();
        within(&mut db, create).unwrap();
        let mut store = Store::new();
        let mut e = start(&mut store);
        for value in [0.375, 1.0, 0.75] {
            e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
                .unwrap();
        }
        keep(&mut db, "pupil", &mut e);
        let older = rows(&db, "knotrail_tick");
        let was = e.session().revision_at(1);
        e.intervene(&mut store, 0, PROMPT, Some(value)).unwrap();
        if e.session().revision_at(1) == was {
            continue;
        }
        keep(&mut db, "pupil", &mut e);
        let (_, tick, content, digest) = &older[1];
        let sql = "UPDATE knotrail_tick SET content=?1,digest=?2 WHERE tick=?3";
        db.execute(sql, params![content, digest, tick]).unwrap();
        assert!(matches!(inspect(&mut db, "pupil"), Err(Failed::Ticks)));
        e.withdraw(&mut store, 1, WAITS).unwrap();
        keep(&mut db, "pupil", &mut e);
        tried += 1;
        inspect(&mut db, "pupil").unwrap();
    }
    assert!(tried > 0);
}
