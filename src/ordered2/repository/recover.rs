//! A copy in order of a repository whose rows are not.
use super::{
    backup::{copy_rows, free, give_packs},
    files::{found, hex, take, Files},
    heads,
    meta::{self, may_write, random},
    notes::{self, RECOVERED},
    publish::saved,
    seal,
    segments::{packs, Listing},
    sessions, sql, Durability, Note, Repository,
};
use crate::{
    ordered2::{
        history::ancestry,
        place::{at, directory, target},
        Damage, Failure, Store, Verify,
    },
    read_only, Pin,
};
use rusqlite::{Connection, ErrorCode};
use std::{
    fs::{self, File},
    io::ErrorKind::{InvalidData, InvalidInput},
    path::{self, Path},
    time::SystemTime,
};

/// How many rows of each table lay in another place than their number says, and were put
/// in order by [`Repository::recover`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Recovered {
    /// Rows that say which segments are in the database.
    pub segments: usize,
    /// Parts of these segments.
    pub parts: usize,
    /// Notes about commits.
    pub notes: usize,
}
impl Recovered {
    fn is_nothing(self) -> bool {
        self.segments + self.parts + self.notes == 0
    }
    /// What the new repository says about it. The format page has every line.
    fn note(self, from: &Repository, [digest, listing]: [Pin; 2]) -> Note {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let text = format!(
            "{RECOVERED} 1\nlineage {}\ncopy {}\ndigest {}\nlisting {}\nsegments {}\nparts {}\nnotes {}\n\
             seconds {}\n",
            hex(&from.lineage),
            hex(&from.files.copy),
            hex(&digest),
            hex(&listing),
            self.segments,
            self.parts,
            self.notes,
            since.unwrap_or_default().as_secs(),
        );
        Note {
            kind: RECOVERED.into(),
            data: text.into_bytes(),
        }
    }
}
/// Put a table of a new file in the order of its numbers, and say how many rows moved.
/// Only the places change. Two rows with one number are refused, since nobody can say
/// which is right.
fn sort(db: &Connection, (numbers, sort): (&str, &str), part: Damage) -> Result<usize, Failure> {
    let read = || -> rusqlite::Result<Vec<i64>> {
        let mut stmt = db.prepare(numbers)?;
        let found = stmt.query_map([], |r| r.get(0))?;
        found.collect()
    };
    let found = read()?;
    let mut sorted = found.clone();
    sorted.sort_unstable();
    seal::in_order(&sorted, part)?;
    if found == sorted {
        return Ok(0);
    }
    let done = db.execute_batch(sort);
    done.map_err(|e| match e.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => Failure::Damaged(part),
        _ => e.into(),
    })?;
    match read()? == sorted {
        true => Ok(found.iter().zip(&sorted).filter(|(a, b)| a != b).count()),
        false => Err(Failure::Damaged(part)),
    }
}
/// Everything that a copy holds, read from its own files. Its rows were moved, so nothing
/// is taken over from the original here.
fn check_whole(db: &Connection, files: &Files) -> Result<(), Failure> {
    seal::check(db)?;
    notes::check_content(db)?;
    sessions::check(db)?;
    let mut store = Store::new();
    for pack in packs(db, files)? {
        let attached = store.attach(fs::read(&pack.path)?, pack.pin, Verify::Now);
        attached.map_err(|e| at(InvalidData, format!("a pack is damaged ({e})"), &pack.path))?;
    }
    let mut listing = Listing::to_write(db)?;
    listing.check_parts(db)?;
    for held in &mut listing.0 {
        store.attach(held.whole(db)?, held.pin, Verify::Now)?;
    }
    for (_, tip, commits) in heads::all(db)? {
        let found = ancestry(&store, &[tip], usize::MAX)?.len();
        if i64::try_from(found) != Ok(commits) {
            return Err(Failure::Damaged(Damage::Branches));
        }
    }
    ancestry(&store, &saved(db)?, usize::MAX)?;
    Ok(())
}
impl Repository {
    /// Make a new repository of one whose rows are out of order, with everything that it
    /// has, and say what was out of order. The original is only read and stays as it is.
    ///
    /// This is for a repository that is refused as [`Failure::Damaged`] because rows of
    /// segments, of their parts or of notes have changed places in the database. Nothing
    /// is left out or changed. Only the places of rows are others.
    ///
    /// The new one is then read back: every list, every note, every object, and every commit
    /// that a branch or a saved session needs. If anything of that is lost or changed, this
    /// is refused, and nothing is left of the new one.
    ///
    /// **What sessions keep for each tick, and their results, are copied and not compared
    /// yet.** If that is damaged, it still is in the new one. So open every session
    /// afterwards.
    ///
    /// If nothing is out of order, this is refused as [`InvalidInput`](std::io::ErrorKind::InvalidInput), and
    /// [`Self::backup`] does it.
    ///
    /// **The new one says that it was recovered,** in a note of the kind
    /// `knotrail.recovered` with what this returns, the original and the time of the
    /// system clock, on which nothing rests. Backups keep it, and [`Self::check_heads`]
    /// gives it.
    ///
    /// If this is refused, take the last good backup. Without one, load with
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
        let done = files.write_new(take, |partial, file| {
            files.has_links(partial)?;
            let recovered = read_only::look(from, |db| {
                // Somebody can have spoiled an earlier try.
                file.set_len(0)?;
                Self::with(db, from)?.recover_into(partial, &files)
            })?;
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
        let db = copy_rows(&self.db, partial)?;
        // The seal of the copy is a new one, and must not hide damage.
        seal::check(&db)?;
        let digest = seal::digest(&db)?;
        let recovered = Recovered {
            segments: sort(&db, (sql::SEQUENCES, sql::SORT_SEGMENTS), Damage::Segments)?,
            parts: sort(&db, (sql::PART_NUMBERS, sql::SORT_PARTS), Damage::Segments)?,
            notes: sort(&db, (sql::NOTE_NUMBERS, sql::SORT_NOTES), Damage::Notes)?,
        };
        notes::check_content(&db)?;
        let listing = Listing::to_write(&db)?.digest();
        let tx = db.unchecked_transaction()?;
        notes::add(&tx, &[recovered.note(self, [digest, listing])])?;
        seal::renew(&tx)?;
        tx.commit()?;
        give_packs(&db, &self.files, files)?;
        check_whole(&db, files).map_err(|e| match e {
            Failure::Graph(_) => Failure::Damaged(Damage::Segments),
            e => e,
        })?;
        if recovered.is_nothing() {
            let what = "nothing in it is out of order, so make a backup of it";
            return Err(at(InvalidInput, what, &self.files.file).into());
        }
        meta::complete(&db)?;
        db.close().map_err(|(_, e)| e)?;
        Ok(recovered)
    }
}
