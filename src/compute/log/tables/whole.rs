//! What SQLite finds when it checks the whole file.
//!
//! Only this shows whether results may be dropped. SQLite gives back every page that a
//! tree names, also one that belongs to another tree, and says nothing. So damage in the
//! map of the file, which says whose each page is, is refused and never repaired in place.
use super::{sql, Failed};
use crate::ordered2::Failure;
use rusqlite::{ErrorCode, Transaction};
use std::collections::BTreeSet;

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
    /// The same within any other table.
    pub other: Option<String>,
    /// All else, also what this version of SQLite says for the first time.
    pub map: Option<String>,
}
impl Found {
    pub fn is_clean(&self) -> bool {
        self.derived.is_none() && self.other.is_none() && self.map.is_none()
    }
    /// What keeps everybody from repairing the results in place.
    fn beyond(self) -> Option<String> {
        self.map.or(self.other)
    }
}
/// Reads the whole file.
pub(super) fn check(tx: &Transaction<'_>) -> Result<Found, Failed> {
    let mut find = tx.prepare(sql::DERIVED_TREES)?;
    let trees = find.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.to_string())))?;
    let trees: Vec<(String, String)> = trees.collect::<rusqlite::Result<_>>()?;
    let names = BTreeSet::from_iter(trees.iter().map(|(name, _)| name.as_str()));
    let roots = BTreeSet::from_iter(trees.iter().map(|(_, root)| root.as_str()));

    let mut found = Found::default();
    let mut check = tx.prepare(sql::CHECK)?;
    let mut rows = check.query([])?;
    loop {
        let row = match rows.next().map_err(Failed::from) {
            Ok(Some(row)) => row,
            Ok(None) => break,
            // The check gives up where it cannot go on.
            Err(failed) if is_malformed(&failed) => {
                found.map.get_or_insert_with(|| failed.to_string());
                break;
            }
            Err(failed) => return Err(failed),
        };
        let said: String = row.get(0)?;
        let lines = said
            .lines()
            .filter(|line| !["ok", "", HEADING].contains(line));
        for line in lines {
            let (what, place) = parts(line);
            let is_derived = match what.as_str() {
                ORDER => Some(roots.contains(place)),
                what if IN_PLACE.contains(&what) => Some(names.contains(place)),
                _ => None,
            };
            let kind = match is_derived {
                Some(true) => &mut found.derived,
                Some(false) => &mut found.other,
                None => &mut found.map,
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
            (_, Some(said)) => Failed::File(said),
            (true, None) => Failed::Derived,
            (false, None) => failed,
        },
    }
}
/// Drop every result, if nothing but these tables is damaged. If they are not damaged
/// and `is_wanted` is not set, they stay. [`finish`] has to follow.
pub(in crate::compute) fn recover(tx: &Transaction<'_>, is_wanted: bool) -> Result<(), Failed> {
    let found = check(tx)?;
    let is_needed = is_wanted || found.derived.is_some();
    if let Some(said) = found.beyond() {
        return Err(Failed::File(said));
    }
    match is_needed {
        true => Ok(tx.execute_batch(sql::FORGET)?),
        false => Ok(()),
    }
}
/// Refuse to commit a repair that left anything damaged.
pub(in crate::compute) fn finish(tx: &Transaction<'_>) -> Result<(), Failed> {
    let found = check(tx)?;
    let is_left = found.derived.clone().or(found.beyond());
    is_left.map_or(Ok(()), |said| Err(Failed::File(said)))
}
#[cfg(test)]
mod tests {
    use super::{parts, IN_PLACE, ORDER};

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
