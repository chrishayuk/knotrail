//! What a repository says about itself: its format, who it is, whether it is
//! complete, and what a reader has to understand.
use super::{
    files::{is_lost, lost, Files},
    seal, sql,
};
use crate::{
    database::{has_table, is_empty},
    ordered2::{place::at, Damage, Failure},
    read_only, Pin,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    fs::File,
    io::{
        self,
        ErrorKind::{Interrupted, Unsupported},
        Read as _,
    },
    ops::Range,
    path::{Path, PathBuf},
};

/// "KTRL". SQLite keeps it in the header of the file.
const APPLICATION: i64 = 0x4b54_524c;
/// Where it stands there.
const APPLICATION_AT: Range<usize> = 68..72;
const FORMAT: i64 = 2;
/// The table that versions before 0.9 always made.
const OLDER: &str = "ordered2_head";
/// The table of a file of sessions from before 0.9.
const SAVED: &str = "compute_session";

/// Whether everything that belongs to a repository is there.
#[derive(Clone, Copy)]
pub(super) enum State {
    BeingMade = 0,
    Complete = 1,
}
/// What the features of a repository ask of a program that does not know them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Read,
    Write,
    Nothing,
}
impl Need {
    /// A need that nobody knows may be the strictest.
    fn of(text: &str) -> Self {
        match text {
            "write" => Self::Write,
            "none" => Self::Nothing,
            _ => Self::Read,
        }
    }
}
/// Names and highest versions of the features that this version understands.
const KNOWN: &[(&str, i64)] = &[
    #[cfg(feature = "compute")]
    (SESSIONS, 1),
    #[cfg(feature = "dense")]
    (super::dense::DENSE, super::dense::VERSION),
    #[cfg(feature = "dense")]
    (super::dense::PLACES, super::dense::VERSION),
    #[cfg(feature = "dense")]
    (super::changes::CHANGES, super::changes::VERSION),
    #[cfg(feature = "dense")]
    (super::changes::LISTS, super::changes::VERSION),
    #[cfg(feature = "dense")]
    (super::derived::NO_INCOMING, super::derived::VERSION),
    #[cfg(feature = "dense")]
    (super::derived::NO_OWNERS, super::derived::VERSION),
];
/// Saved sessions name commits that a compaction has to keep.
pub(super) const SESSIONS: &str = "sessions";

/// Refuse a feature that this version does not know, if it asks for that.
fn features(db: &Connection, file: &Path, refused: Need) -> Result<(), Failure> {
    let mut stmt = db.prepare_cached(sql::FEATURES)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (name, version): (String, i64) = (row.get(0)?, row.get(1)?);
        let need = Need::of(row.get_ref(2)?.as_str().unwrap_or_default());
        let is_known = |known: &(&str, i64)| known.0 == name && version <= known.1;
        if need == refused && !KNOWN.iter().any(is_known) {
            let verb = match need {
                Need::Write => "written",
                _ => "read",
            };
            let what = format!(
                "it cannot be {verb} without the feature {name}, version {version}, \
                 which this version does not know"
            );
            return Err(at(Unsupported, what, file).into());
        }
    }
    Ok(())
}
/// Ask this in the transaction that is going to write.
pub(super) fn may_write(db: &Connection, file: &Path) -> Result<(), Failure> {
    // Somebody else may have added either kind since it was opened.
    features(db, file, Need::Read)?;
    features(db, file, Need::Write)?;
    parts(db, file)
}
/// Which tables have a sum. A feature that adds one is refused above by whoever
/// does not know it.
fn parts(db: &Connection, file: &Path) -> Result<(), Failure> {
    let mut stmt = db.prepare_cached(sql::SUMS)?;
    let names = stmt.query_map([], |r| r.get(0))?;
    let names = names.collect::<rusqlite::Result<Vec<String>>>()?;
    let mut expected = vec![seal::name(Damage::Branches), seal::name(Damage::Notes)];
    if db.query_row(sql::HAS_FEATURE, [SESSIONS], |r| r.get(0))? {
        expected.push(seal::name(Damage::Sessions));
    }
    let known = [Damage::Branches, Damage::Notes, Damage::Sessions].map(seal::name);
    if let Some(name) = names.iter().find(|name| !known.contains(&name.as_str())) {
        let what = format!("it has a list of {name}, which this version does not know");
        return Err(at(Unsupported, what, file).into());
    }
    match names == expected {
        true => Ok(()),
        false => Err(Failure::Damaged(Damage::Repository)),
    }
}
pub(super) fn random(db: &Connection) -> Result<Pin, Failure> {
    Ok(db.query_row(sql::RANDOM, [], |r| r.get(0))?)
}
/// Make an empty and complete repository of this database.
pub(super) fn begin(db: &Connection) -> Result<(), Failure> {
    db.execute_batch(sql::SCHEMA)?;
    db.pragma_update(None, sql::APPLICATION, APPLICATION)?;
    let (lineage, copy) = (random(db)?, random(db)?);
    let complete = State::Complete as i64;
    let row = params![FORMAT, lineage, copy, complete, [0u8; 32]];
    seal::one_row(db.execute(sql::BEGIN_META, row)?, Damage::Repository)?;
    seal::begin(db, Damage::Branches)?;
    seal::begin(db, Damage::Notes)?;
    seal::renew(db)
}
/// Give a copy its own number. It is unfinished from then on.
pub(super) fn set_copy(db: &Connection, copy: &Pin) -> Result<(), Failure> {
    let row = params![copy, State::BeingMade as i64];
    seal::one_row(db.execute(sql::NEW_COPY, row)?, Damage::Repository)
}
/// Say that everything that belongs to it is there, and seal that.
pub(super) fn complete(db: &Connection) -> Result<(), Failure> {
    let set = db.execute(sql::SET_STATE, [State::Complete as i64])?;
    seal::one_row(set, Damage::Repository)?;
    seal::renew(db)
}
/// What a SQLite database is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recognised {
    /// A repository, of whatever format since v0.9.
    Repository,
    /// A repository written by v0.4 to v0.8. knotrail-convert converts it.
    Older,
    /// Sessions that v0.4 to v0.8 saved in a file of their own.
    /// No later version reads them.
    Sessions,
    /// Something else, or nothing yet.
    Other,
}
pub(super) fn recognise(db: &Connection) -> rusqlite::Result<Recognised> {
    let application: i64 = db.pragma_query_value(None, sql::APPLICATION, |r| r.get(0))?;
    Ok(match application {
        APPLICATION => Recognised::Repository,
        _ if has_table(db, OLDER)? => Recognised::Older,
        _ if has_table(db, SAVED)? => Recognised::Sessions,
        _ => Recognised::Other,
    })
}
/// Whether the database says without its log that it is a repository, of whatever
/// format. Creating one writes that before there is a log.
pub(super) fn is_ours(file: &Path) -> bool {
    let application = |db: &Connection| db.pragma_query_value(None, sql::APPLICATION, |r| r.get(0));
    read_only::alone(file, |db| application(db).ok()) == Some(APPLICATION)
}
/// Whether a writer of this version may put in order what a stopped process left at
/// a repository. It may if the database says this format without its log and no
/// feature that has to be known, or if only the creation was begun, and not even a
/// format can be read.
pub(super) fn may_repair(file: &Path) -> bool {
    let is_known = |db: &Connection| {
        let refused = features(db, file, Need::Read).err();
        // Any other error is one of reading, which may be what has to be repaired.
        let is_refused = matches!(refused, Some(Failure::Io(e)) if e.kind() == Unsupported);
        Some(format(db).ok()? == FORMAT && !is_refused)
    };
    read_only::alone(file, is_known).unwrap_or_else(|| read_only::never_was(file))
}
/// Whether a file that a stopped process was creating is empty or begins like a
/// repository. Creating one writes its first page first. Ask this only if nobody has
/// the file open, since reading it without SQLite ends the locks of this process.
pub(super) fn is_begun(file: &Path) -> io::Result<bool> {
    let mut begins = vec![];
    let end = APPLICATION_AT.end as u64;
    File::open(file)?.take(end).read_to_end(&mut begins)?;
    let number = begins.get(APPLICATION_AT);
    let is_ours = number == Some(&(APPLICATION as u32).to_be_bytes()[..]);
    Ok(begins.is_empty() || is_ours)
}
fn format(db: &Connection) -> Result<i64, Failure> {
    let format = db.query_row(sql::FORMAT, [], |r| r.get(0)).optional()?;
    format.ok_or(Failure::Damaged(Damage::Repository))
}
/// Refuse what [`read`] refuses because this version does not know it. This compares
/// no lists.
pub(super) fn understood(db: &Connection, file: &Path) -> Result<(), Failure> {
    let is_known = expect(db, file).is_ok()
        && format(db).is_ok_and(|format| format == FORMAT)
        && features(db, file, Need::Read).is_ok()
        && parts(db, file).is_ok();
    match is_known {
        true => Ok(()),
        false => read(db, file, PathBuf::new()).map(drop),
    }
}
/// Refuse what is no repository by its name.
fn expect(db: &Connection, file: &Path) -> Result<(), Failure> {
    let refuse = |what: &str| Err(at(Unsupported, what, file).into());
    match recognise(db)? {
        Recognised::Repository => Ok(()),
        Recognised::Older => refuse(
            "a repository of an older format, written by v0.4 to v0.8. \
             knotrail-convert converts it",
        ),
        Recognised::Sessions => refuse(
            "sessions saved by v0.4 to v0.8 in a file of their own, which this version does \
             not read. The file stays as it is. v0.7.7 reads it, and v0.8 too if v0.4.2 or \
             later wrote it",
        ),
        Recognised::Other if is_empty(db)? && is_lost(file)? => Err(lost(file)),
        Recognised::Other => refuse("not a repository"),
    }
}
/// Lineage and copy of a complete repository that this version can read.
/// Ask this at one moment.
pub(super) fn read(db: &Connection, file: &Path, real: PathBuf) -> Result<(Pin, Files), Failure> {
    let refuse = |kind, what: &str| Err(at(kind, what, file).into());
    expect(db, file)?;
    let format = format(db)?;
    if format != FORMAT {
        let what = format!("a repository of format {format}, and this version reads {FORMAT}");
        return refuse(Unsupported, &what);
    }
    seal::check(db)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(1)?, r.get(2)?, r.get(3)?));
    let (lineage, copy, state): (Pin, Pin, i64) = db.query_row(sql::META, [], columns)?;
    if state != State::Complete as i64 {
        let what = "it is unfinished. Whoever was making it has stopped or is still at it";
        return refuse(Interrupted, what);
    }
    features(db, file, Need::Read)?;
    parts(db, file)?;
    Ok((lineage, Files { file: real, copy }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_need_that_nobody_knows_is_the_strictest() {
        for (text, need) in [
            ("read", Need::Read),
            ("write", Need::Write),
            ("none", Need::Nothing),
            ("None", Need::Read),
            ("", Need::Read),
        ] {
            assert_eq!(Need::of(text), need, "{text}");
        }
    }
}
