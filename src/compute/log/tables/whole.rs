//! What SQLite finds when it checks the whole file.
//!
//! Only this shows whether results may be dropped. SQLite gives back every page that a
//! tree names, also one that belongs to another tree, and says nothing. So damage in the
//! map of the file, which says whose each page is, is refused and never repaired in place.
use super::{sql, Failed};
use crate::{ordered2::Failure, Error};
use rusqlite::{ErrorCode, Transaction};
use std::collections::BTreeMap;

/// Damage that leaves every page with its tree: what stands in the rows, their order and
/// what an index lacks or has too many. A number stands as `#`, and the name of the
/// table or index, which can have a column behind it, comes last.
const IN_PLACE: [&str; 11] = [
    "row # missing from index",
    "row # values differ from index",
    "rowid not at end-of-record for row # of index",
    "wrong # of entries in index",
    "non-unique entry in index",
    "row not in PRIMARY KEY order for",
    "CHECK constraint failed in",
    "NULL value in",
    "non-BLOB value in",
    "non-INT value in",
    "non-INTEGER value in",
];
/// The only one that names a tree by its first page.
const ORDER: &str = "Tree # page # cell # Rowid # out of order";
const HEADING: &str = "*** in database main ***";

/// The first message of each kind.
#[derive(Default)]
pub(super) struct Found {
    /// Within the tables of results, and only what can be repaired there.
    pub derived: Option<String>,
    /// The same within the rows of ticks, which their own contents can put in order.
    pub ticks: Option<String>,
    /// The same within any other table.
    pub other: Option<String>,
    /// All else, also what this version of SQLite says for the first time.
    pub map: Option<String>,
}
impl Found {
    pub fn is_clean(&self) -> bool {
        self.derived.is_none() && self.ticks.is_none() && self.beyond().is_none()
    }
    /// What keeps everybody from repairing anything in place.
    pub fn beyond(&self) -> Option<&String> {
        self.map.as_ref().or(self.other.as_ref())
    }
}
/// Reads the whole file.
pub(super) fn check(tx: &Transaction<'_>) -> Result<Found, Failed> {
    let mut find = tx.prepare(sql::DERIVED_TREES)?;
    let columns = |r: &rusqlite::Row<'_>| {
        let (name, root, is_tick) = (r.get(0)?, r.get::<_, i64>(1)?, r.get(2)?);
        Ok([(name, is_tick), (root.to_string(), is_tick)])
    };
    // By name and by first page. No name is a number.
    let trees = find.query_map([], columns)?;
    let trees: Vec<[(String, bool); 2]> = trees.collect::<rusqlite::Result<_>>()?;
    let trees = BTreeMap::from_iter(trees.into_iter().flatten());

    let mut check = tx.prepare(sql::CHECK)?;
    let said = check.query_map([], |r| r.get(0))?;
    sort(said, &trees)
}
/// What each message is about. These are the trees that can be repaired, by name and by
/// first page, and whether they hold ticks.
fn sort(
    messages: impl Iterator<Item = rusqlite::Result<String>>,
    trees: &BTreeMap<String, bool>,
) -> Result<Found, Failed> {
    let mut found = Found::default();
    for said in messages {
        let said = match said.map_err(Failed::from) {
            Ok(said) => said,
            // The check gives up where it cannot go on.
            Err(failed) if is_malformed(&failed) => {
                found.map.get_or_insert_with(|| failed.to_string());
                break;
            }
            Err(failed) => return Err(failed),
        };
        let lines = said
            .lines()
            .filter(|line| !["ok", "", HEADING].contains(line));
        for line in lines {
            let (what, place) = parts(line);
            let is_in_place = what == ORDER || IN_PLACE.contains(&what.as_str());
            let kind = match (is_in_place, trees.get(place)) {
                (false, _) => &mut found.map,
                (true, Some(false)) => &mut found.derived,
                (true, Some(true)) => &mut found.ticks,
                (true, None) => &mut found.other,
            };
            kind.get_or_insert_with(|| line.into());
        }
    }
    Ok(found)
}
/// A message without its numbers, and the table, index or first page that it names.
fn parts(line: &str) -> (String, &str) {
    let is_number = |word: &str| word.trim_end_matches(':').parse::<i64>().is_ok();
    let words: Vec<&str> = line.split(' ').collect();
    let plain = |words: &[&str]| {
        let plain = words.iter();
        let plain = plain.map(|word| if is_number(word) { "#" } else { word });
        plain.collect::<Vec<_>>().join(" ")
    };
    match words.as_slice() {
        ["Tree", root, ..] => (plain(&words), root),
        [what @ .., place] => (plain(what), place.split('.').next().unwrap_or(place)),
        [] => (String::new(), ""),
    }
}
/// The first thing that is wrong in the file, and whether that is only in what
/// [`forget_results`](crate::compute::Sessions::forget_results) can repair.
pub(crate) fn damage(tx: &Transaction<'_>) -> Result<Option<(String, bool)>, Failure> {
    let found = match check(tx) {
        Ok(found) => found,
        Err(failed) if is_malformed(&failed) => return Ok(Some((failed.to_string(), false))),
        Err(Failed::Store(failure)) => return Err(failure),
        Err(_) => return Err(Error::Damaged.into()),
    };
    if let Some(said) = found.beyond() {
        return Ok(Some((said.clone(), false)));
    }
    Ok(found.derived.or(found.ticks).map(|said| (said, true)))
}
fn is(failed: &Failed, code: ErrorCode) -> bool {
    let Failed::Store(Failure::Database(error)) = failed else {
        return false;
    };
    error.sqlite_error_code() == Some(code)
}
/// Whether a row is not one of its table, for example because its page is another
/// table's, or SQLite calls the file malformed.
pub(super) fn is_malformed(failed: &Failed) -> bool {
    use rusqlite::Error::*;
    let Failed::Store(Failure::Database(error)) = failed else {
        return false;
    };
    let is_another = matches!(
        error,
        InvalidColumnType(..) | FromSqlConversionFailure(..) | IntegralValueOutOfRange(..)
    );
    is_another || error.sqlite_error_code() == Some(ErrorCode::DatabaseCorrupt)
}
/// Say with one name that the tables of results contradict themselves, if they do. A
/// search that did not find a row can lead to a second one. But SQLite calls any part of
/// a file malformed.
pub(super) fn as_derived(tx: &Transaction<'_>, failed: Failed) -> Failed {
    let is_ours = is_malformed(&failed) || is(&failed, ErrorCode::ConstraintViolation);
    match explain(tx, failed) {
        failed if is_ours && !matches!(failed, Failed::File(_)) => Failed::Derived,
        failed => failed,
    }
}
/// Say what is damaged, if SQLite says only that something is.
pub(in crate::compute) fn explain(tx: &Transaction<'_>, failed: Failed) -> Failed {
    if !is_malformed(&failed) && !is(&failed, ErrorCode::ConstraintViolation) {
        return failed;
    }
    match check(tx) {
        Err(_) => failed,
        Ok(found) => match (found.derived.is_some(), found.beyond()) {
            (_, Some(said)) => Failed::File(said.clone()),
            (true, None) => Failed::Derived,
            (false, None) => failed,
        },
    }
}
#[cfg(test)]
mod tests {
    use super::{check, parts, sort, Found, IN_PLACE, ORDER};
    use crate::compute::tables::create;
    use rusqlite::{ffi, Connection, Error};
    use std::collections::BTreeMap;

    fn sorted(messages: Vec<rusqlite::Result<&str>>) -> Option<Found> {
        let trees = [("7", false), ("knotrail_result", false), ("9", true)];
        let trees = trees.map(|(tree, is_tick)| (tree.to_owned(), is_tick));
        let messages = messages.into_iter().map(|said| said.map(Into::into));
        sort(messages, &BTreeMap::from(trees)).ok()
    }
    #[test]
    fn a_tree_that_is_not_known_is_none_of_the_results() {
        let order = |tree| format!("Tree {tree} page 12 cell 3: Rowid 4 out of order");
        let found = sorted(vec![Ok(&order(7))]).unwrap();
        assert!(found.derived.is_some() && found.beyond().is_none());
        let found = sorted(vec![Ok(&order(9))]).unwrap();
        assert!(found.ticks.is_some() && found.beyond().is_none());
        for tree in [1, 70, 77] {
            let found = sorted(vec![Ok(&order(tree))]).unwrap();
            assert!(found.derived.is_none() && found.other.is_some(), "{tree}");
        }
        let foreign = "wrong # of entries in index knotrail_result_free";
        assert!(sorted(vec![Ok(foreign)]).unwrap().other.is_some());
    }
    #[test]
    fn a_check_that_did_not_end_is_no_sound_file() {
        let failure = |code| Err(Error::SqliteFailure(ffi::Error::new(code), None));
        let found = sorted(vec![Ok("ok"), failure(ffi::SQLITE_CORRUPT)]).unwrap();
        assert!(found.map.is_some() && !found.is_clean());
        for code in [ffi::SQLITE_INTERRUPT, ffi::SQLITE_IOERR, ffi::SQLITE_NOMEM] {
            assert!(sorted(vec![Ok("ok"), failure(code)]).is_none());
        }
        assert!(sorted(vec![Ok("ok")]).unwrap().is_clean());
    }
    #[test]
    fn no_damage_is_hidden_behind_other_damage() {
        let mut db = Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        create(&tx).unwrap();
        tx.execute_batch(
            "PRAGMA ignore_check_constraints=1;
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<300)
            INSERT INTO knotrail_derived SELECT i,0,0,x'00',0,0,x'00' FROM n;
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<300)
            INSERT INTO knotrail_session SELECT i,'s'||i,4,x'00',x'00' FROM n;
            PRAGMA ignore_check_constraints=0;",
        )
        .unwrap();
        let found = check(&tx).unwrap();
        assert!(found.derived.is_some() && found.other.is_some());
    }

    #[test]
    fn a_message_is_known_or_says_that_the_map_is_damaged() {
        let known = |line| {
            let (what, place) = parts(line);
            let is_known = what == ORDER || IN_PLACE.contains(&what.as_str());
            is_known.then(|| place.to_owned())
        };
        for (line, place) in [
            ("row 7 missing from index some_index", "some_index"),
            ("wrong # of entries in index some_index", "some_index"),
            ("row not in PRIMARY KEY order for some", "some"),
            ("NULL value in some.column", "some"),
            ("Tree 11 page 12 cell 3: Rowid -44 out of order", "11"),
        ] {
            assert_eq!(known(line).as_deref(), Some(place), "{line}");
        }
        for line in [
            "Tree 11 page 12 cell 3: 2nd reference to page 9",
            "Tree 11 page 12: btreeInitPage() returns error code 11",
            "Multiple uses for byte 4000 of page 12",
            "Page 12: never used",
            "Freelist: size is 3 but should be 4",
            "something about index some_index",
        ] {
            assert_eq!(known(line), None, "{line}");
        }
    }
}
