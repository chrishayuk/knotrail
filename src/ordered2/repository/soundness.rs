//! What SQLite finds when it reads a whole file.
use super::{advised, files::found, Repository};
use crate::{ordered2::Failure, read_only};
use rusqlite::{Connection, ErrorCode};
use std::path::Path;

/// Whether SQLite cannot read the file as a database.
fn is_malformed(e: &rusqlite::Error) -> bool {
    let code = e.sqlite_error_code();
    matches!(
        code,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}
/// Every page, the list of free ones and every tree. Without a number SQLite stops after a
/// hundred messages. This is the largest.
const WHOLE: &str = "PRAGMA integrity_check(2147483647)";

/// What is wrong in the whole file.
pub(crate) fn whole(db: &Connection) -> rusqlite::Result<Vec<String>> {
    find(db, WHOLE)
}
/// One line for each thing that is wrong in what `check` covers, and none if nothing is.
pub(super) fn find(db: &Connection, check: &str) -> rusqlite::Result<Vec<String>> {
    match db.prepare(check) {
        Ok(mut check) => lines(check.query_map([], |r| r.get(0))?),
        Err(e) => lines([Err(e)].into_iter()),
    }
}
/// The same from the rows of the answer.
pub(crate) fn lines(
    rows: impl Iterator<Item = rusqlite::Result<String>>,
) -> rusqlite::Result<Vec<String>> {
    const RIGHT: &str = "ok";
    const HEADING: &str = "*** in database";
    let mut lines = vec![];
    for said in rows {
        match said {
            Ok(said) => {
                let said = said.lines().filter(|l| !l.is_empty() && *l != RIGHT);
                lines.extend(said.filter(|l| !l.starts_with(HEADING)).map(String::from));
            }
            // The check gives up where it cannot go on.
            Err(e) if is_malformed(&e) => {
                lines.push(e.to_string());
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(lines)
}
impl Repository {
    /// Let SQLite check the whole file, and give what it finds in its own words, one line
    /// for each. No line means that every page, the list of free pages and every index is
    /// as it has to be. This reads all of the file and changes nothing.
    ///
    /// **Write nothing more to a file in which this finds something.** SQLite can free a
    /// page that belongs to another table and not notice it. The other checks here can all
    /// succeed beside such damage. This one in turn does not know what the rows mean, so
    /// it takes no place of [`Self::check_heads`] or of loading with
    /// [`Verify::Now`](super::Verify::Now), and it does not look into packs.
    ///
    /// It opens the file like [`Self::look`], also if it is too damaged for that, and
    /// takes as long as reading all of it. `docs/cli.md` has the costs.
    pub fn check_file(file: &Path) -> Result<Vec<String>, Failure> {
        found(file)?;
        read_only::look(file, |db| Ok(whole(&db)?)).map_err(|e| advised(file, e))
    }
}
