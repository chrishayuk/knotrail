//! A copy in order of a repository whose rows are not.
#[cfg(feature = "compute")]
use super::rescued;
use super::{
    advised,
    backup::{copy_rows, free, give_packs, use_log},
    files::{found, hex, take, Files},
    heads,
    meta::{self, may_write, random},
    notes::{self, RECOVERED},
    seal,
    segments::{packs, Listing},
    sessions, soundness, sql, Durability, Note, Repository,
};
use crate::{
    database::has_table,
    ordered2::{
        history::ancestry,
        place::{at, directory, target},
        Damage, Failure, Store, Verify,
    },
    read_only, Pin,
};
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, ErrorCode,
};
use std::{
    fs::{self, File},
    io::ErrorKind::{self, InvalidData, InvalidInput},
    path::{self, Path},
    time::SystemTime,
};

/// SQLite takes this for as many pages as there are.
const ALL_PAGES: i32 = -1;

/// What [`Repository::recover`] did. Of everything up to the checkpoints it is how many
/// rows lay in another place than their number says, and were put in order.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Recovered {
    /// Rows that say which segments are in the database.
    pub segments: usize,
    /// Parts of these segments.
    pub parts: usize,
    /// Notes about commits.
    pub notes: usize,
    /// Saved sessions.
    pub sessions: usize,
    /// Entries of their logs.
    pub entries: usize,
    /// What they keep for each tick.
    pub ticks: usize,
    /// Checkpoints. The numbers that say their places are SQLite's own.
    pub checkpoints: usize,
    /// How many indexes were made again from their tables, because they did not fit them.
    pub indexes: usize,
    /// How many rows about results of sessions were left out. That is all of them, damaged
    /// or not. They are computed again.
    pub left_out: usize,
    /// Whether SQLite found something wrong in `knotrail_doubt`, the table that says which
    /// results were found to be wrong. It was made again from the logs, which say the same.
    pub doubt_again: bool,
    /// Whether SQLite found something wrong in `knotrail_dropped`, the table that says for
    /// which lost results a call pays. The copy begins it anew in any case, because it has no
    /// results. So nothing is known of them, and a call may be charged for more than in a
    /// session that never stopped, and for less only by what the opening itself takes from
    /// a checkpoint or learns again.
    pub dropped_again: bool,
    /// Checkpoints that are not what the log of their session says. The rows that are there
    /// were taken over as they are, and nobody goes on from one of these.
    pub unfit_checkpoints: Vec<UnfitCheckpoint>,
}
/// A checkpoint whose row is lost or has another content, or that no entry names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub struct UnfitCheckpoint {
    /// The number of the session in this repository.
    pub(super) id: i64,
    /// The number of its entry.
    pub entry: u64,
    /// The name of the session.
    pub session: String,
}
impl Recovered {
    /// What the new repository says about it. The format page has every line.
    fn note(&self, from: &Repository, [digest, listing]: [Pin; 2]) -> Note {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let unfit = self.unfit_checkpoints.iter();
        let unfit: String = unfit
            .map(|one| format!(" {}:{}", one.id, one.entry))
            .collect();
        let text = format!(
            "{RECOVERED} 1\nlineage {}\ncopy {}\ndigest {}\nlisting {}\nsegments {}\nparts {}\nnotes {}\n\
             sessions {}\nentries {}\nticks {}\ncheckpoints {}\n\
             indexes {}\nleft_out {}\nunfit_checkpoints {}{unfit}\nseconds {}\n{}",
            hex(&from.lineage),
            hex(&from.files.copy),
            hex(&digest),
            hex(&listing),
            self.segments,
            self.parts,
            self.notes,
            self.sessions,
            self.entries,
            self.ticks,
            self.checkpoints,
            self.indexes,
            self.left_out,
            self.unfit_checkpoints.len(),
            since.unwrap_or_default().as_secs(),
            [
                (self.doubt_again, "doubt_again 1\n"),
                (self.dropped_again, "dropped_again 1\n"),
            ]
            .map(|(is, line)| if is { line } else { "" })
            .concat(),
        );
        Note {
            kind: RECOVERED.into(),
            data: text.into_bytes(),
        }
    }
}
/// A table in which the place of a row has to follow from its numbers.
struct Ordered {
    table: &'static str,
    /// What its rows are ordered by, or the same twice if one number says all.
    by: [&'static str; 2],
    columns: &'static str,
    part: Damage,
}
const SEGMENTS: Ordered = Ordered {
    table: "knotrail_segment",
    by: ["sequence", "sequence"],
    columns: "sequence,level,pin,length,objects,part",
    part: Damage::Segments,
};
const PARTS: Ordered = Ordered {
    table: "knotrail_part",
    by: ["part", "part"],
    columns: "part,data",
    part: Damage::Segments,
};
const NOTES: Ordered = Ordered {
    table: "knotrail_note",
    by: ["sequence", "sequence"],
    columns: "sequence,kind,pin,data",
    part: Damage::Notes,
};
const SESSIONS: Ordered = Ordered {
    table: "knotrail_session",
    by: ["id", "id"],
    columns: "id,name,format,digest,content",
    part: Damage::Sessions,
};
const ENTRIES: Ordered = Ordered {
    table: "knotrail_log",
    by: ["session", "number"],
    columns: "session,number,digest,entry",
    part: Damage::Sessions,
};
const TICKS: Ordered = Ordered {
    table: "knotrail_tick",
    by: ["session", "tick"],
    columns: "session,tick,digest,content",
    part: Damage::Sessions,
};
/// SQLite keeps these by a number of its own.
const CHECKPOINTS: Ordered = Ordered {
    table: "knotrail_checkpoint",
    by: ["rowid", "rowid"],
    columns: "rowid,session,number,content",
    part: Damage::Sessions,
};
/// Put a table of a new file in the order of its numbers, and say how many rows moved.
/// Only the places change. Two rows with one number are refused, since nobody can say
/// which is right.
fn sort(db: &Connection, what: &Ordered) -> Result<usize, Failure> {
    let Ordered {
        table,
        by: [first, second],
        columns,
        part,
    } = *what;
    if !has_table(db, table)? {
        return Ok(0);
    }
    let read = || -> rusqlite::Result<Vec<(i64, i64)>> {
        let numbers = format!("SELECT {first},{second} FROM {table} NOT INDEXED");
        let mut stmt = db.prepare(&numbers)?;
        let found = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        found.collect()
    };
    let found = read()?;
    let mut sorted = found.clone();
    sorted.sort_unstable();
    seal::in_order(&sorted, part)?;
    if found == sorted {
        return Ok(0);
    }
    // Without the signs SQLite would take the rows to be in order already.
    let done = db.execute_batch(&format!(
        "CREATE TEMP TABLE sorted AS SELECT {columns} FROM main.{table} NOT INDEXED
             ORDER BY +{first},+{second};
         DELETE FROM main.{table};
         INSERT INTO main.{table}({columns}) SELECT * FROM temp.sorted;
         DROP TABLE temp.sorted;"
    ));
    done.map_err(|e| match e.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => Failure::Damaged(part),
        _ => e.into(),
    })?;
    match read()? == sorted {
        true => Ok(found.iter().zip(&sorted).filter(|(a, b)| a != b).count()),
        false => Err(Failure::Damaged(part)),
    }
}
/// What a copy can do without. The logs say which results were found to be wrong, and what
/// calls pay for only depends on results, which a copy has not.
const OPTIONAL: [&str; 2] = ["knotrail_doubt", "knotrail_dropped"];
/// Copy every row, but none of those tables in which SQLite finds anything wrong. Says which
/// were left out. SQLite can copy a damaged page and say nothing, so it is asked before.
fn copy_readable(from: &Connection, partial: &Path) -> Result<(Connection, [bool; 2]), Failure> {
    let mut is_left_out = [false; 2];
    for (table, is_left_out) in OPTIONAL.iter().zip(&mut is_left_out) {
        let check = format!("PRAGMA integrity_check(\"{table}\")");
        *is_left_out = has_table(from, table)? && !soundness::find(from, &check)?.is_empty();
    }
    if is_left_out == [false; 2] {
        return Ok((copy_rows(from, partial)?, is_left_out));
    }
    let all = OPTIONAL.iter().zip(is_left_out);
    let without: Vec<_> = all.filter(|(_, is)| *is).map(|(table, _)| *table).collect();
    Ok((copy_pages(from, partial, &without)?, is_left_out))
}
/// Copy every row but those of these tables, which are empty in the copy.
pub(super) fn copy_without(
    from: &Connection,
    partial: &Path,
    tables: &[&str],
) -> Result<Connection, Failure> {
    let mut made = vec![];
    for table in tables {
        let mut all = from.prepare(sql::MADE_BY)?;
        let all = all.query_map([table], |r| r.get::<_, String>(0))?;
        made.extend(all.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    let db = copy_pages(from, partial, tables)?;
    db.execute_batch(&made.join(";"))?;
    Ok(db)
}
fn copy_pages(from: &Connection, partial: &Path, without: &[&str]) -> Result<Connection, Failure> {
    // A temporary file of SQLite. It gets the pages as they are, and nobody reads those of
    // a table that the schema does not name.
    let mut pages = Connection::open("")?;
    match Backup::new(from, &mut pages)?.step(ALL_PAGES)? {
        StepResult::Done => {}
        _ => return Err(ErrorKind::ResourceBusy.into()),
    }
    let without = without.join("','");
    pages.execute_batch(&format!(
        "PRAGMA writable_schema=ON;
         DELETE FROM sqlite_schema WHERE tbl_name IN ('{without}');
         PRAGMA writable_schema=RESET;"
    ))?;
    copy_rows(&pages, partial)
}
/// Empty the tables of results, and say how many rows they had.
fn leave_out(db: &Connection) -> Result<usize, Failure> {
    let mut rows = 0;
    for table in sql::DERIVED {
        if has_table(db, table)? {
            let count = format!("SELECT count(*) FROM {table} NOT INDEXED");
            rows += db.query_row(&count, [], |r| r.get::<_, i64>(0))? as usize;
            db.execute_batch(&format!("DELETE FROM {table}"))?;
        }
    }
    Ok(rows)
}
/// Make every index again that does not fit its table, and say how many. Nothing is lost,
/// since an index says only what its table says.
fn index_again(db: &Connection) -> Result<usize, Failure> {
    let mut stmt = db.prepare(sql::INDEXES)?;
    let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let all = all.collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    let mut made = 0;
    for (index, table) in all {
        let check = format!("PRAGMA integrity_check(\"{table}\")");
        if !soundness::find(db, &check)?.is_empty() {
            match db.execute_batch(&format!("REINDEX main.\"{index}\"")) {
                // Two rows of the table are alike. That is for the checks of the table.
                Err(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {}
                // Without this the check of the whole new file would still refuse it.
                done => made += done.map(|()| 1)?,
            }
        }
    }
    Ok(made)
}
/// Everything that a copy holds, read from its own files. Its rows were moved, so nothing
/// is taken over from the original here but its lineage.
fn check_whole(db: &Connection, files: &Files, lineage: &Pin) -> Result<(), Failure> {
    seal::check(db)?;
    notes::check_content(db)?;
    sessions::check(db)?;
    let mut store = Store::new();
    for pack in packs(db, files)? {
        #[cfg(feature = "dense")]
        if matches!(pack.form()?, super::dense::Form::Changed { .. }) {
            super::changes::expect(db)?;
            continue;
        }
        let attached = pack.attach_to(&mut store, fs::read(&pack.path)?, Verify::Now);
        attached.map_err(|e| at(InvalidData, format!("a pack is damaged ({e})"), &pack.path))?;
    }
    Listing::to_write(db)?.check_parts(db)?;
    super::add_segments(db, files, &mut store, Verify::Now)?;
    for (_, tip, commits) in heads::all(db)? {
        let found = ancestry(&store, &[tip], usize::MAX)?.len();
        if i64::try_from(found) != Ok(commits) {
            return Err(Failure::Damaged(Damage::Branches));
        }
    }
    #[cfg(feature = "compute")]
    rescued::check(db, lineage, &store)?;
    #[cfg(not(feature = "compute"))]
    let _ = lineage;
    Ok(())
}
impl Repository {
    /// Make a new repository of one whose rows are out of order, with everything that it
    /// has, and say what was out of order. The original is only read and stays as it is.
    ///
    /// This is for a repository that is refused as [`Failure::Damaged`] because rows of
    /// segments, of their parts, of notes or of saved sessions have changed places in the
    /// database. Only the
    /// places of these rows are others. An index that does not fit its table is made again.
    ///
    /// **Results of sessions are left out,** always and all of them. They follow from the
    /// logs, and nothing that was rescued rests on them. So a session that is
    /// opened has no value before it is settled again.
    ///
    /// The new one is then read back: every list, every note, every object, and every commit
    /// that a branch or a saved session needs. If anything of that is lost or changed, this
    /// is refused, and nothing is left of the new one.
    ///
    /// So is every saved session: its log, that what it keeps for each tick is what the log
    /// says, and that every commit it names is there. A program without the feature
    /// `compute` cannot read that, and refuses a repository with sessions. A checkpoint that
    /// is not what the log says is taken over as it is and named in [`Recovered`].
    ///
    /// Last, SQLite checks the whole new file, as in [`Self::check_file`], and finds nothing,
    /// or this is refused as [`InvalidData`](std::io::ErrorKind::InvalidData).
    ///
    /// If nothing is out of order or damaged, this is refused as [`InvalidInput`](std::io::ErrorKind::InvalidInput), and
    /// [`Self::backup`] does it. If only a checkpoint is damaged, the message names it:
    /// neither of the two repairs that, and the session opens without it.
    ///
    /// **The new one says that it was recovered,** in a note of the kind
    /// `knotrail.recovered` with what this returns, the original and the time of the
    /// system clock, on which nothing rests. Backups keep it, and [`Self::check_heads`]
    /// gives it.
    ///
    /// It copies the whole file first, so it also refuses if a page of an index or of saved
    /// results cannot be read, though neither is taken over. Only the table that says which
    /// results were found to be wrong is made again from the logs then.
    ///
    /// If this is refused, take the last good backup. Without one, open a copy and load with
    /// [`Verify::OnRead`], ask [`verify_history`](crate::ordered2::verify_history) for each
    /// branch, and give those that pass to [`Self::restore`]. That can be some of them or
    /// none. It saves no session, no commit that only a session needs, and not the note above.
    ///
    /// It needs the memory for the whole history. As for a backup, the name must be free,
    /// the file system must have hard links, and the new one has the lineage of the
    /// original.
    pub fn recover(from: &Path, to: &Path) -> Result<(Self, Recovered), Failure> {
        found(from)?;
        let to = path::absolute(target(to))?;
        free(&to)?;
        let copy = random(&Connection::open_in_memory()?)?;
        let files = Files { file: to, copy };
        let done = files.write_new(take, |partial, mut file| {
            files.has_links(partial)?;
            let recovered = read_only::look(from, |db| {
                // Somebody can have spoiled an earlier try.
                file.set_len(0)?;
                Self::with(db, from)?.recover_into(partial, &files)
            })
            .map_err(|e| advised(from, e))?;
            use_log(&mut file)?;
            file.sync_all()?;
            // The packs keep their names before the database gets its own.
            File::open(directory(&files.file))?.sync_all()?;
            Ok((files.file.clone(), recovered))
        });
        let recovered = done.inspect_err(|_| files.remove_all())?;
        File::open(directory(&files.file))?.sync_all()?;
        Ok((Self::open(&files.file, Durability::Device)?, recovered))
    }
    fn recover_into(&self, partial: &Path, files: &Files) -> Result<Recovered, Failure> {
        // Whoever does not know everything cannot say that everything is there.
        self.sealed(|db| may_write(db, &self.files.file))?;
        let (db, [doubt_again, dropped_again]) = copy_readable(&self.db, partial)?;
        // The seal of the copy is a new one, and must not hide damage.
        seal::check(&db)?;
        let digest = seal::digest(&db)?;
        let was_right = !doubt_again && !dropped_again && soundness::whole(&db)?.is_empty();
        let left_out = leave_out(&db)?;
        let recovered = Recovered {
            segments: sort(&db, &SEGMENTS)?,
            parts: sort(&db, &PARTS)?,
            notes: sort(&db, &NOTES)?,
            sessions: sort(&db, &SESSIONS)?,
            entries: sort(&db, &ENTRIES)?,
            ticks: sort(&db, &TICKS)?,
            checkpoints: sort(&db, &CHECKPOINTS)?,
            indexes: index_again(&db)?,
            left_out,
            doubt_again,
            dropped_again,
            #[cfg(feature = "compute")]
            unfit_checkpoints: rescued::unfit(&db, &self.lineage)?,
            #[cfg(not(feature = "compute"))]
            unfit_checkpoints: vec![],
        };
        // An index can have hidden a changed name until now. The new seal must not cover it.
        seal::check(&db)?;
        notes::check_content(&db)?;
        let listing = Listing::to_write(&db)?.digest();
        let tx = db.unchecked_transaction()?;
        #[cfg(feature = "compute")]
        {
            if doubt_again {
                crate::compute::tables::doubt_again(&tx, &self.db)?;
            }
            crate::compute::tables::unlist(&tx)?;
        }
        notes::add(&tx, &[recovered.note(self, [digest, listing])])?;
        seal::renew(&tx)?;
        tx.commit()?;
        give_packs(&db, &self.files, files)?;
        check_whole(&db, files, &self.lineage).map_err(|e| match e {
            Failure::Graph(_) => Failure::Damaged(Damage::Segments),
            e => e,
        })?;
        if was_right {
            // A copy is sound also where a page of the original hid rows.
            let lines = soundness::whole(&self.db)?;
            if let soundness::Judged::Lost(said) = soundness::judge(&self.db, &lines)? {
                return Err(Failure::File(said));
            }
            let mut what = String::from("nothing in it is out of order, so make a backup of it");
            if let Some(UnfitCheckpoint { entry, session, .. }) =
                recovered.unfit_checkpoints.first()
            {
                what = format!(
                    "nothing in it is out of order, and only a checkpoint is damaged: that of \
                     entry {entry} of the saved session {session:?}. Neither this nor a backup \
                     repairs it. The session opens without it, and may compute more"
                );
            }
            return Err(at(InvalidInput, &what, &self.files.file).into());
        }
        meta::complete(&db)?;
        if let Some(first) = soundness::whole(&db)?.first() {
            let what = format!("it is damaged in a way that cannot be recovered ({first})");
            return Err(at(InvalidData, what, &self.files.file).into());
        }
        // Whatever is refused when it is opened is refused before it has its name.
        meta::read(&db, &files.file, files.file.clone())?;
        db.close().map_err(|(_, e)| e)?;
        Ok(recovered)
    }
}
