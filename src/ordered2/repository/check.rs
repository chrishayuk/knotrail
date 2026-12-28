//! What SQLite finds when it reads a whole file.
use super::{files::found, sql, Repository};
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
/// One line for each thing that is wrong, and none if nothing is.
pub(super) fn whole(db: &Connection, check: &str) -> rusqlite::Result<Vec<String>> {
    const RIGHT: &str = "ok";
    const HEADING: &str = "*** in database";
    let mut lines = vec![];
    let mut read = || -> rusqlite::Result<()> {
        let mut check = db.prepare(check)?;
        let mut rows = check.query([])?;
        while let Some(row) = rows.next()? {
            let said: String = row.get(0)?;
            let said = said.lines().map(str::trim);
            let said = said.filter(|l| !l.is_empty() && *l != RIGHT);
            lines.extend(said.filter(|l| !l.starts_with(HEADING)).map(String::from));
        }
        Ok(())
    };
    match read() {
        // The check gives up where it cannot go on.
        Err(e) if is_malformed(&e) => lines.push(e.to_string()),
        done => done?,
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
        read_only::look(file, |db| Ok(whole(&db, sql::CHECK_FILE)?))
    }
}
