//! Making a repository of commits that somebody has already.
use super::{
    backup::free,
    files::{take, Files},
    heads,
    levels::add_pack,
    meta::{self, random, State},
    notes, seal,
    segments::packs,
    sql, Note, Repository,
};
use crate::{
    database::connect,
    ordered2::{
        history::{ancestry, Walk},
        place::{at, directory, target},
        Failure, Graph, Store, Verify,
    },
    Error, Pin,
};
use rusqlite::{params, Connection, OpenFlags};
use std::{
    fs::{self, File},
    io::ErrorKind::InvalidData,
    path::{self, Path},
};

impl Repository {
    /// Make a repository with these branches and notes out of commits that a
    /// store holds. They keep their pins. The history goes into one pack, and no
    /// history may have more commits than the limit.
    ///
    /// All of it is read back and compared with the digests, every branch is
    /// opened and its commits are counted. Only then does the database get its
    /// name, as with [`Self::backup`], which says what a stopped process can
    /// leave and what the file system must have. Refuses a name that is taken as
    /// [`std::io::ErrorKind::AlreadyExists`].
    ///
    /// The repository is not opened. That writes to it, and whoever is stopped
    /// meanwhile leaves what only a writer can put in order.
    pub fn restore(
        file: &Path,
        store: &Store<'_>,
        branches: &[(String, Pin)],
        notes: &[Note],
        limit: usize,
    ) -> Result<(), Failure> {
        notes::may_say(notes)?;
        let file = path::absolute(target(file))?;
        free(&file)?;
        let copy = random(&Connection::open_in_memory()?)?;
        let files = Files { file, copy };
        let done = files.write_new(take, |partial, new| {
            files.has_links(partial)?;
            fill(partial, &files, store, (branches, notes), limit)?;
            new.sync_all()?;
            // The pack keeps its name before the database gets its own.
            File::open(directory(&files.file))?.sync_all()?;
            Ok((files.file.clone(), ()))
        });
        done.inspect_err(|_| {
            // Best effort. Nobody else has files with this number.
            for left in files.all().unwrap_or_default() {
                let _ = fs::remove_file(left);
            }
        })?;
        let synced = File::open(directory(&files.file)).and_then(|names| names.sync_all());
        synced.map_err(|e| {
            let what = format!(
                "it is complete, but a loss of power can still take its name away, since the \
                 directory could not be synced ({e})"
            );
            at(e.kind(), what, &files.file).into()
        })
    }
}
fn fill(
    partial: &Path,
    files: &Files,
    store: &Store<'_>,
    (branches, notes): (&[(String, Pin)], &[Note]),
    limit: usize,
) -> Result<(), Failure> {
    let mut db = connect(partial, OpenFlags::empty())?;
    db.execute_batch(sql::NO_JOURNAL)?;
    let tx = db.transaction()?;
    meta::begin(&tx)?;
    tx.execute(sql::NEW_COPY, params![files.copy, State::BeingMade as i64])?;
    let tips: Vec<Pin> = branches.iter().map(|(_, tip)| *tip).collect();
    let order = Walk::default().add(store, &tips, limit)?;
    if !order.is_empty() {
        let pack = files.install(|out| store.pack(&order, out))?;
        add_pack(&tx, &pack)?;
    }
    let mut heads = vec![];
    for (branch, tip) in branches {
        let commits = ancestry(store, &[*tip], limit)?.len() as i64;
        heads.push((branch.as_str(), (*tip, commits)));
    }
    heads.sort_unstable();
    if heads.windows(2).any(|two| two[0].0 == two[1].0) {
        return Err(Error::Stale.into());
    }
    heads::fill(&tx, &heads)?;
    notes::add(&tx, notes)?;
    seal::renew(&tx)?;
    tx.commit()?;
    check(&db, files, branches, limit)?;
    db.execute(sql::SET_STATE, [State::Complete as i64])?;
    seal::renew(&db)?;
    db.close().map_err(|(_, e)| e)?;
    Ok(())
}
/// Read back what was written, and nothing of where it came from.
fn check(
    db: &Connection,
    files: &Files,
    branches: &[(String, Pin)],
    limit: usize,
) -> Result<(), Failure> {
    let mut store = Store::new();
    for pack in packs(db, files)? {
        store.attach(fs::read(&pack.path)?, pack.pin, Verify::Now)?;
    }
    seal::check(db)?;
    notes::check(db)?;
    let heads = heads::all(db)?;
    let mut expected = branches.to_vec();
    expected.sort_unstable();
    let mut is_same = heads.len() == expected.len();
    for ((branch, tip, commits), expected) in heads.into_iter().zip(expected) {
        Graph::open(&store, tip)?;
        let found = ancestry(&store, &[tip], limit)?.len();
        is_same &= (branch, tip) == expected && i64::try_from(found) == Ok(commits);
    }
    match is_same {
        true => Ok(()),
        false => {
            let what = "what was written does not come back";
            Err(at(InvalidData, what, &files.file).into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{commit, Body, Edit};

    /// It is written well and changes before it is read back.
    #[test]
    fn reading_back_notices_every_changed_byte() {
        let mut store = Store::new();
        let edits = [Edit::PutNode(1, Body::new("Op", 1, &[]).unwrap())];
        let first = commit(&store, &[], &edits).unwrap();
        let tip = first.admit(&mut store).unwrap();
        let name = format!("knotrail-read-back-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).unwrap();
        let file = directory.join("graph");
        let branches = [("main".to_string(), tip)];
        Repository::restore(&file, &store, &branches, &[], 1).unwrap();
        let db = connect(&file, OpenFlags::empty()).unwrap();
        let (_, files) = meta::read(&db, &file, file.clone()).unwrap();
        check(&db, &files, &branches, 1).unwrap();
        let pack = packs(&db, &files).unwrap().remove(0).path;
        let whole = fs::read(&pack).unwrap();
        for at in 0..whole.len() {
            let mut bytes = whole.clone();
            bytes[at] ^= 1;
            fs::write(&pack, bytes).unwrap();
            assert!(check(&db, &files, &branches, 1).is_err(), "{at}");
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
