//! The seal of a repository, worked out once more after docs/ordered2-format.md and
//! without the code of the engine.
#![allow(dead_code)]
use knotrail::{pin, Pin};
use rusqlite::{params, types::ValueRef, Connection};
use std::path::Path;

const HEADS: &str = "branch,tip,commits FROM knotrail_head ORDER BY branch";
const NOTES: &str = "sequence,kind,pin FROM knotrail_note NOT INDEXED";
const SESSIONS: &str = "id,name,format,digest FROM knotrail_session NOT INDEXED";
const HAS_SESSIONS: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_feature WHERE name='sessions')";

fn text(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u64).to_le_bytes(), bytes].concat()
}
/// The columns of each row behind each other.
fn rows(db: &Connection, select: &str) -> Vec<Vec<u8>> {
    let mut stmt = db.prepare(&format!("SELECT {select}")).unwrap();
    let columns = stmt.column_count();
    let row = |r: &rusqlite::Row<'_>| {
        let one = |i| match r.get_ref_unwrap(i) {
            ValueRef::Integer(n) => n.to_le_bytes().to_vec(),
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => text(bytes),
            other => panic!("{other:?}"),
        };
        Ok((0..columns).flat_map(one).collect())
    };
    let rows = stmt.query_map([], row).unwrap();
    rows.map(Result::unwrap).collect()
}
fn digests(db: &Connection, table: &str, select: &str) -> Vec<Pin> {
    let rows = rows(db, select).into_iter();
    rows.map(|row| pin(&[text(table.as_bytes()), row].concat()))
        .collect()
}
type Sums = Vec<(String, i64, Vec<u8>)>;
fn sums(db: &Connection) -> Sums {
    let mut parts = vec![
        ("heads", "knotrail_head", HEADS),
        ("notes", "knotrail_note", NOTES),
    ];
    if db.query_row(HAS_SESSIONS, [], |r| r.get(0)).unwrap() {
        parts.push(("sessions", "knotrail_session", SESSIONS));
    }
    let sum = |(part, table, select): (&str, &str, &str)| {
        let all = digests(db, table, select);
        let word = |i: usize| {
            let words = all
                .iter()
                .map(|digest| digest[8 * i..][..8].try_into().unwrap());
            words.map(u64::from_le_bytes).fold(0, u64::wrapping_add)
        };
        let sum = (0..4).flat_map(|i| word(i).to_le_bytes()).collect();
        (part.to_string(), all.len() as i64, sum)
    };
    parts.into_iter().map(sum).collect()
}
fn whole(db: &Connection) -> Pin {
    let mut all = text(b"knotrail_meta");
    all.extend(rows(db, "format,lineage,copy,state FROM knotrail_meta").concat());
    for list in [
        "part,rows,sum FROM knotrail_sum ORDER BY part",
        "name,version,need FROM knotrail_feature ORDER BY name",
        "pin,length,objects FROM knotrail_pack ORDER BY pin",
    ] {
        let rows = rows(db, list);
        all.extend((rows.len() as u64).to_le_bytes());
        all.extend(rows.concat());
    }
    pin(&all)
}
/// Names all segments in the database.
pub fn listing(db: &Connection) -> Pin {
    let select = "sequence,level,pin,length,objects,part FROM knotrail_segment ORDER BY +sequence";
    pin(&[text(b"knotrail_segment"), rows(db, select).concat()].concat())
}
fn column<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> Vec<T> {
    let mut stmt = db.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}
/// Seal whatever the tables say, as somebody would who changes a file on purpose.
pub fn seal(db: &Connection) {
    let names: Vec<String> = column(db, "SELECT branch FROM knotrail_head ORDER BY branch");
    for (name, digest) in names.iter().zip(digests(db, "knotrail_head", HEADS)) {
        let set = "UPDATE knotrail_head SET digest=?2 WHERE branch=?1";
        db.execute(set, params![name, digest]).unwrap();
    }
    db.execute("DELETE FROM knotrail_sum", []).unwrap();
    for row in sums(db) {
        let add = "INSERT INTO knotrail_sum(part,rows,sum) VALUES(?1,?2,?3)";
        db.execute(add, row).unwrap();
    }
    seal_meta(db);
}
/// Seal only the row about the repository, the features and the packs.
pub fn seal_meta(db: &Connection) {
    db.execute("UPDATE knotrail_meta SET digest=?1", [whole(db)])
        .unwrap();
}
/// Change a repository that nobody has open, and seal it.
pub fn change(file: &Path, sql: &str) {
    let db = Connection::open(file).unwrap();
    db.execute_batch(sql).unwrap();
    seal(&db);
}
/// What was kept has to be what comes out if it is all made from nothing.
pub fn check(db: &Connection) {
    let mut stmt = db
        .prepare("SELECT part,rows,sum FROM knotrail_sum ORDER BY part")
        .unwrap();
    let kept = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    let kept: Sums = kept.unwrap().map(Result::unwrap).collect();
    assert_eq!(kept, sums(db));
    let digest: Vec<Pin> = column(db, "SELECT digest FROM knotrail_meta");
    assert_eq!(digest, [whole(db)]);
    let kept: Vec<Pin> = column(db, "SELECT digest FROM knotrail_head ORDER BY branch");
    assert_eq!(kept, digests(db, "knotrail_head", HEADS));
}
pub fn check_file(file: &Path) {
    check(&Connection::open(file).unwrap());
}
