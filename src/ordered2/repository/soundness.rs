//! What SQLite finds when it reads a whole file.
use super::{advised, files::found, Repository};
use crate::{ordered2::Failure, read_only};
use rusqlite::{params, Connection, ErrorCode};
use std::path::Path;

/// Whether SQLite cannot read the file as a database.
pub(super) fn is_malformed(e: &rusqlite::Error) -> bool {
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
/// What can be computed again from the rest. **Every other table is evidence,** also one
/// that this version does not know. The last one only numbers the results.
pub(super) const RESULTS: [&str; 5] = [
    "knotrail_derived",
    "knotrail_result",
    "knotrail_placed",
    "knotrail_dropped",
    "sqlite_sequence",
];
/// The list of all others. It has no entry of its own.
const SCHEMA: &str = "sqlite_schema";
const TREES: &str = "SELECT type='table',name,tbl_name,rootpage FROM sqlite_schema
     WHERE rootpage>0";
/// Whether a page is one of this table's own, and not of an index.
const IS_PAGE_OF: &str = "SELECT EXISTS(SELECT 1 FROM dbstat WHERE name=?1 AND pageno=?2)";
/// SQLite says no more than this many things about one table.
const MOST: usize = 100;
/// Only an index is concerned, whose name comes last. If SQLite finds nothing else, each row
/// is there in its table. **It cannot say which of the two was changed.**
const OF_INDEX: [&str; 4] = [
    "missing from index ",
    "values differ from index ",
    "rowid not at end-of-record for row ",
    "wrong # of entries in index ",
];
fn is_of_index(line: &str) -> bool {
    OF_INDEX.iter().any(|what| line.contains(what))
}
/// A page that two have, or one that is free and in use. That concerns whoever has it, and
/// the next write can go there.
fn is_shared(line: &str) -> bool {
    line.contains("reference to page") || line.to_ascii_lowercase().contains("freelist")
}
/// What is said of a page and not of whom it belongs to.
fn is_of_page(line: &str) -> bool {
    line.starts_with("Fragmentation of ")
        || line.starts_with("Multiple uses for byte ")
        || line.starts_with("Page ") && line.ends_with(": never used")
}
/// What damage means for a copy of the file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Judged {
    /// Every row of the evidence is there. These are indexes of it that are not right.
    Whole(Vec<String>),
    /// Something of the evidence may be lost, and this says why.
    Lost(String),
}
/// One tree of a table, by its first page.
struct Tree {
    is_table: bool,
    name: String,
    table: String,
    root: i64,
}
/// Whether what was found in the whole file concerns anything but results.
///
/// Most messages about a page do not say whose it is. So each table is asked for by itself,
/// and whatever SQLite says then is about that one or its indexes. What cannot be given to
/// one table counts as lost.
pub(super) fn judge(db: &Connection, lines: &[String]) -> rusqlite::Result<Judged> {
    let Some(first) = lines.first() else {
        return Ok(Judged::Whole(vec![]));
    };
    if let Some(shared) = lines.iter().find(|line| is_shared(line)) {
        return Ok(Judged::Lost(shared.clone()));
    }
    let trees = db.prepare(TREES).and_then(|mut all| {
        let tree = |r: &rusqlite::Row<'_>| {
            Ok(Tree {
                is_table: r.get(0)?,
                name: r.get(1)?,
                table: r.get(2)?,
                root: r.get(3)?,
            })
        };
        all.query_map([], tree)?
            .collect::<rusqlite::Result<Vec<_>>>()
    });
    let trees = match trees {
        Ok(trees) => trees,
        Err(e) if is_malformed(&e) => return Ok(Judged::Lost(first.clone())),
        Err(e) => return Err(e),
    };
    let tables = trees.iter().filter(|tree| tree.is_table);
    let tables = tables.map(|tree| tree.name.as_str()).chain([SCHEMA]);
    let mut said = vec![];
    let mut indexes = vec![];
    // Whether anything that can be made again can have lost a page.
    let mut lose_pages = false;
    for table in tables {
        let own = find(db, &format!("PRAGMA integrity_check(\"{table}\")"))?;
        if !RESULTS.contains(&table) {
            for line in &own {
                match index_of(db, &trees, table, line)? {
                    Some(index) if has_every_row(db, table, &index) => indexes.push(index),
                    _ => return Ok(Judged::Lost(line.clone())),
                }
            }
            if own.len() >= MOST {
                return Ok(Judged::Lost(own[0].clone()));
            }
        }
        lose_pages |= match RESULTS.contains(&table) {
            true => !own.is_empty(),
            false => own.iter().any(|line| !is_of_index(line)),
        };
        said.extend(own);
    }
    // Nothing of the evidence is missing. All else has to be about what was found above.
    let results = |line: &String| {
        let mut words = line.split(' ');
        let is_tree = words.next() == Some("Tree");
        let root = words.next().and_then(|root| root.parse().ok());
        let last = line.rsplit(' ').next().unwrap_or_default();
        let name = last.split('.').next().unwrap_or_default();
        trees.iter().any(|tree| {
            let is_it = tree.name == name || is_tree && Some(tree.root) == root;
            is_it && RESULTS.contains(&tree.table.as_str())
        })
    };
    let is_known =
        |line: &&String| said.contains(line) || results(line) || is_of_page(line) && lose_pages;
    if let Some(line) = lines.iter().find(|line| !is_known(line)) {
        return Ok(Judged::Lost(line.clone()));
    }
    indexes.sort_unstable();
    indexes.dedup();
    Ok(Judged::Whole(indexes))
}
/// These say what their rows have to add up to, and that was compared.
const SUMMED: [&str; 4] = [
    "knotrail_feature",
    "knotrail_pack",
    "knotrail_note",
    "knotrail_session",
];
/// Whether each entry of an index has its row in the table. If a page of the table is an
/// older one, SQLite finds nothing wrong in it, and **only an entry without a row tells that
/// the row is lost.** False too if that cannot be compared.
fn has_every_row(db: &Connection, table: &str, index: &str) -> bool {
    let compare = || -> rusqlite::Result<bool> {
        let mut columns = vec![];
        if !SUMMED.contains(&table) {
            let mut all = db.prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")?;
            let all = all.query_map([index], |r| r.get::<_, String>(0))?;
            columns = all.collect::<rusqlite::Result<_>>()?;
        }
        columns.push("rowid".into());
        let columns = columns.join(",");
        let lacking = format!(
            "SELECT NOT EXISTS(SELECT {columns} FROM \"{table}\" INDEXED BY \"{index}\"
             EXCEPT SELECT {columns} FROM \"{table}\" NOT INDEXED)"
        );
        db.query_row(&lacking, [], |r| r.get(0))
    };
    compare().unwrap_or(false)
}
/// Which index of this table alone a message is about. None if it can be the table.
fn index_of(
    db: &Connection,
    trees: &[Tree],
    table: &str,
    line: &str,
) -> rusqlite::Result<Option<String>> {
    let mut all = trees
        .iter()
        .filter(|tree| !tree.is_table && tree.table == table);
    let last = line.rsplit(' ').next().unwrap_or_default();
    let found = match line.strip_prefix("Tree ") {
        Some(rest) => {
            let root = rest.split(' ').next().and_then(|root| root.parse().ok());
            all.find(|tree| Some(tree.root) == root)
        }
        None if is_of_index(line) => all.find(|tree| tree.name == last),
        None if is_of_page(line) => {
            let Ok(page) = last.parse::<i64>() else {
                return Ok(None);
            };
            for tree in all {
                match db.query_row(IS_PAGE_OF, params![tree.name, page], |r| r.get(0)) {
                    Ok(true) => return Ok(Some(tree.name.clone())),
                    Ok(false) => {}
                    // Without this table nobody can say.
                    Err(_) => return Ok(None),
                }
            }
            None
        }
        None => None,
    };
    Ok(found.map(|tree| tree.name.clone()))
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
