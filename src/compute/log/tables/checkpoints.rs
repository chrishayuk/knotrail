//! Rows of checkpoints, and what receipts say against them.
use super::{entry, find_in, known, known_as, sql, whole, Failed, Known};
use crate::{
    compute::log::{checkpoint, Checkpoint, Entry, Fact, Kind, Log},
    ordered2::sessions::{self, Listed},
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::collections::BTreeMap;

/// Keep a checkpoint with a saved log. Its entry has to be saved already, in this
/// transaction or an earlier one.
///
/// Refused as [`Error::Missing`] if no entry names it, and as [`Failed::Checkpoint`]
/// if it cannot be found after the write.
pub fn keep(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    checkpoint: &Checkpoint,
) -> Result<(), Failed> {
    keep_in(tx, (lineage, name, false), checkpoint)
}
/// The same in a save, which knows whether it has [`seen`](super::seen) the session.
pub(in crate::compute) fn keep_in(
    tx: &Transaction<'_>,
    (lineage, name, is_seen): (&Pin, &str, bool),
    checkpoint: &Checkpoint,
) -> Result<(), Failed> {
    let found = find_in(tx, is_seen, name)?.ok_or(Error::Missing)?;
    let (known, row) = known_as(tx, lineage, name, found)?;
    // It stands on the entry before the one that names it.
    let number = checkpoint.on.0 + 1;
    if number >= row.entries {
        return Err(Error::Missing.into());
    }
    let entry = entry(tx, known.id, &row, number)?;
    match entry.fact()? {
        Fact::Checkpoint { checkpoint: is, .. } if is == checkpoint.digest() => {}
        _ => return Err(Error::Missing.into()),
    }
    let columns = params![known.id, number as i64, checkpoint.as_bytes()];
    tx.prepare_cached(sql::ADD_CHECKPOINT)?.execute(columns)?;
    // In a damaged table a row can be added where no search comes past, and SQLite
    // counts it as written all the same. So this searches as every reader does.
    let written = find(tx, &known, number)?;
    match written.as_deref() == Some(checkpoint.as_bytes()) {
        true => Ok(()),
        false => Err(Failed::Checkpoint(number)),
    }
}
fn find(tx: &Connection, known: &Known, number: u64) -> Result<Option<Vec<u8>>, Failed> {
    let mut statement = tx.prepare_cached(sql::CHECKPOINT)?;
    let found = statement.query_row(params![known.id, number as i64], |r| r.get(0));
    Ok(found.optional()?)
}
/// The entries of a log that name a checkpoint, and its digest.
fn marks(log: &Log) -> Vec<(u64, Pin)> {
    let named = |entry: &Entry| match entry.fact() {
        Ok(Fact::Checkpoint { checkpoint, .. }) => Some((entry.number(), checkpoint)),
        _ => None,
    };
    let entries = log.entries.iter();
    let marks = entries.filter(|entry| entry.kind() == Kind::Checkpoint);
    marks.filter_map(named).collect()
}
/// The entry that a checkpoint belongs to. If several name one, the last counts, as in
/// [`Log::attach`].
fn last(marks: &[(u64, Pin)]) -> BTreeMap<Pin, u64> {
    marks.iter().map(|(number, pin)| (*pin, *number)).collect()
}
/// One that is not what the log says, by the row of its session, its entry and the name of
/// the session. Its row is lost, or has another content, or no entry names it.
pub(crate) type Unfit = (i64, u64, String);
/// All of these, in all sessions. A row of no session is refused, since a session was lost
/// with it.
pub(crate) fn unfit(
    tx: &Transaction<'_>,
    lineage: &Pin,
) -> Result<Vec<Unfit>, (Option<String>, Failed)> {
    let all = sessions::all(tx).map_err(|e| (None, Failed::from(e)))?;
    let (mut names, mut named) = (BTreeMap::new(), BTreeMap::new());
    for Listed { name, .. } in all {
        let read = || {
            let (known, row) = known(tx, lineage, &name)?.ok_or(Failed::Session)?;
            Ok((known.id, marks(&whole(tx, known.id, &row, &|| false)?.0)))
        };
        let (id, marks) = read().map_err(|why| (Some(name.clone()), why))?;
        named.extend(marks.into_iter().map(|(entry, pin)| ((id, entry), pin)));
        names.insert(id, name);
    }
    let mut unfit = vec![];
    let mut read = || {
        let mut statement = tx.prepare(sql::EVERY_CHECKPOINT)?;
        let mut rows = statement.query([])?;
        while let Some(r) = rows.next()? {
            let (id, entry, content): (i64, i64, Vec<u8>) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let place = (id, entry as u64);
            if !names.contains_key(&id) {
                return Err(Failed::Session);
            }
            if named.remove(&place) != Some(checkpoint::digest(&content)) {
                unfit.push(place);
            }
        }
        Ok(())
    };
    read().map_err(|why| (None, why))?;
    unfit.extend(named.into_keys());
    unfit.sort_unstable();
    let unfit = unfit.into_iter();
    Ok(unfit
        .map(|(id, entry)| (id, entry, names[&id].clone()))
        .collect())
}
/// Put every whole row of a checkpoint with its log.
pub(super) fn attach_all(tx: &Transaction<'_>, known: &Known, log: &mut Log) -> Result<(), Failed> {
    attach_each(tx, known, log, |checkpoint| checkpoint)
}
/// The same, and of each only what says where a session can go on. **All of each is
/// compared with its digest,** and then its results are let go. See [`again`].
pub(super) fn outline_all(
    tx: &Transaction<'_>,
    known: &Known,
    log: &mut Log,
) -> Result<(), Failed> {
    attach_each(tx, known, log, Checkpoint::without_results)
}
fn attach_each(
    tx: &Transaction<'_>,
    known: &Known,
    log: &mut Log,
    keep: impl Fn(Checkpoint) -> Checkpoint,
) -> Result<(), Failed> {
    let marks = marks(log);
    let last = last(&marks);
    for (number, digest) in marks {
        let found = find(tx, known, number)?;
        if let Some(Ok(checkpoint)) = found.map(|bytes| Checkpoint::read(bytes, digest)) {
            // One that does not belong here is as good as lost.
            _ = log.attach_to(last[&digest], keep(checkpoint));
        }
    }
    Ok(())
}
/// A checkpoint that was found whole before, read again. None if somebody has removed or
/// damaged it since: then nothing is known from it, and its places stay lost.
pub(in crate::compute) fn again(
    tx: &Connection,
    known: &Known,
    number: u64,
    digest: Pin,
) -> Result<Option<Checkpoint>, Failed> {
    let found = find(tx, known, number)?;
    Ok(found.and_then(|bytes| Checkpoint::read(bytes, digest).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compute::{
            log::tables::load,
            log::{checkpoint::commit_at, checkpoint::Content, entry::DECODED, Begin, Subject},
            ExecutionContract,
        },
        ordered2::{Durability, Repository},
    };
    use std::{env, fs, process};

    /// The search as it was in v0.10.0, from the end and through every entry.
    fn searched(log: &mut Log, checkpoint: Checkpoint) -> Result<(), Error> {
        let names = |entry: &Entry| {
            let fact = entry.fact();
            matches!(fact, Ok(Fact::Checkpoint { checkpoint: is, .. }) if is == checkpoint.digest())
        };
        let at = log.entries.iter().rposition(names).ok_or(Error::Missing)?;
        let (earlier, entry) = (&log.entries[..at], &log.entries[at]);
        let Ok(Fact::Checkpoint { ticks, .. }) = entry.fact() else {
            return Err(Error::Missing);
        };
        let on = earlier.last().ok_or(Error::Missing)?;
        let content = &checkpoint.content;
        let start = checkpoint.before.map_or(Some(0), |before| {
            earlier.iter().rev().find_map(|entry| match entry.fact() {
                Ok(Fact::Checkpoint { checkpoint, ticks }) if checkpoint == before => Some(ticks),
                _ => None,
            })
        });
        let belongs = checkpoint.on == (on.number(), on.digest())
            && start.is_some()
            && content.commits.first().map(|(tick, _)| *tick) == start
            && content.ticks == ticks
            && content.contract == log.begin.contract
            && commit_at(&content.commits, ticks) == Some(entry.commit());
        if !belongs {
            return Err(Error::Invalid);
        }
        log.checkpoints.insert(entry.number(), checkpoint);
        Ok(())
    }
    /// As `attach_each` does it, without a file.
    fn directly(log: &mut Log, checkpoint: Checkpoint) -> Result<(), Error> {
        let last = last(&marks(log));
        let at = last.get(&checkpoint.digest()).ok_or(Error::Missing)?;
        log.attach_to(*at, checkpoint)
    }
    const CONTRACT: ExecutionContract = ExecutionContract {
        operations: [1; 32],
        codec: [2; 32],
        numerics: None,
    };
    fn add(log: &mut Log, commit: u8, fact: &Fact<Vec<u8>>) -> (u64, Pin) {
        let next = Entry::seal(log.entries.last(), [commit; 32], None, fact);
        log.entries.push(next);
        (log.last().number(), log.last().digest())
    }
    fn observed(log: &mut Log, tick: u64) -> (u64, Pin) {
        let values = vec![];
        add(log, tick as u8 + 2, &Fact::Observe { tick, values })
    }
    fn named(log: &mut Log, checkpoint: &Checkpoint, ticks: u64) {
        let checkpoint = checkpoint.digest();
        add(
            log,
            ticks as u8 + 1,
            &Fact::Checkpoint { checkpoint, ticks },
        );
    }
    fn begun(name: &str) -> Log {
        let begin = Begin {
            lineage: [7; 32],
            subject: Subject::Session,
            name: name.into(),
            contract: CONTRACT,
        };
        let mut log = Log {
            begin: begin.clone(),
            entries: vec![],
            checkpoints: BTreeMap::new(),
            ran: BTreeMap::new(),
            doubted: 0,
        };
        add(&mut log, 1, &Fact::Begin(begin));
        log
    }
    fn made(on: (u64, Pin), before: Option<Pin>, from: u64, ticks: u64) -> Checkpoint {
        let commits = (from..=ticks).map(|tick| (tick, [tick as u8 + 1; 32]));
        let content = Content {
            contract: CONTRACT,
            methods: None,
            ticks,
            commits: commits.collect(),
            results: BTreeMap::new(),
        };
        Checkpoint::new(on, before, content)
    }
    /// Observations with a checkpoint after every second one, each on the one before.
    fn chained(name: &str) -> (Log, Vec<Checkpoint>) {
        let (mut log, mut all) = (begun(name), Vec::<Checkpoint>::new());
        for tick in 0..8 {
            let on = observed(&mut log, tick);
            if tick % 2 == 1 {
                let before = all.last().map(Checkpoint::digest);
                let next = made(on, before, (tick + 1).saturating_sub(2), tick + 1);
                named(&mut log, &next, tick + 1);
                all.push(next);
            }
        }
        (log, all)
    }
    /// Each log with each checkpoint: whole, cut behind or before one, with entries of
    /// another log, with entries left out, with one that two entries name, and with two on
    /// one entry.
    #[test]
    fn a_checkpoint_goes_where_the_search_found_it_and_nowhere_else() {
        let ((mine, all), (theirs, others)) = (chained("mine"), chained("theirs"));
        let mut logs: Vec<Log> = (0..mine.entries.len() as u64)
            .filter_map(|end| mine.until(end))
            .collect();
        for at in 1..mine.entries.len() {
            let mut exchanged = mine.clone();
            exchanged.entries[at] = theirs.entries[at].clone();
            logs.push(exchanged);
            let mut exchanged = mine.clone();
            exchanged.entries.truncate(at);
            exchanged.entries.extend_from_slice(&theirs.entries[at..]);
            logs.push(exchanged);
        }
        // As opening keeps it: only what names a checkpoint and what one stands on.
        let (is_on, kept) = (|n: u64| all.iter().any(|c| c.on.0 == n), logs.clone());
        for mut log in kept.into_iter().chain([mine.clone()]) {
            log.entries
                .retain(|e| e.number() == 0 || e.kind() == Kind::Checkpoint || is_on(e.number()));
            logs.push(log.clone());
            log.entries.retain(|e| e.kind() != Kind::Observe);
            logs.push(log);
        }
        let mut checkpoints = [&all[..], &others[..]].concat();
        for again in &all {
            // A later entry names it too, right behind the end or after another tick.
            let mut twice = mine.clone();
            named(&mut twice, again, 8);
            logs.push(twice.clone());
            observed(&mut twice, 8);
            named(&mut twice, again, again.content.ticks);
            logs.push(twice);
        }
        // Two that stand on the same entry. The second one is named one entry later.
        let mut two = begun("mine");
        let on = observed(&mut two, 0);
        let (first, second) = (made(on, None, 0, 1), made(on, Some([8; 32]), 0, 1));
        named(&mut two, &first, 1);
        named(&mut two, &second, 1);
        logs.push(two);
        checkpoints.extend([first.clone(), second]);
        // Its own number is wrong, or that of an entry that is not there.
        for number in [0, on.0 + 1, u64::MAX] {
            let wrong = made((number, on.1), None, 0, 1);
            let mut log = begun("mine");
            observed(&mut log, 0);
            named(&mut log, &wrong, 1);
            logs.push(log);
            checkpoints.push(wrong);
        }
        let mut counts = [0; 3];
        for log in &logs {
            for checkpoint in &checkpoints {
                let (mut old, mut new) = (log.clone(), log.clone());
                let expected = searched(&mut old, checkpoint.clone());
                assert_eq!(directly(&mut new, checkpoint.clone()), expected);
                assert_eq!(new.checkpoints, old.checkpoints);
                let mut new = log.clone();
                assert_eq!(new.attach(checkpoint.clone()), expected);
                assert_eq!(new.checkpoints, old.checkpoints);
                counts[match expected {
                    Ok(()) => 0,
                    Err(Error::Missing) => 1,
                    _ => 2,
                }] += 1;
            }
        }
        assert!(counts.iter().all(|count| *count > 10), "{counts:?}");
    }
    /// A session of an old file, to put rows of checkpoints there.
    fn with_rows(name: &str, run: impl FnOnce(&Transaction<'_>, &Known)) {
        let dir = env::temp_dir().join(format!("knotrail-rows-{}-{name}", process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("graph");
        fs::copy("tests/data/vouched-0.9.0.db", &file).unwrap();
        let lineage = Repository::open(&file, Durability::System).map(|repo| repo.lineage());
        let mut db = Connection::open(&file).unwrap();
        let tx = db.transaction().unwrap();
        let Listed { name, .. } = sessions::all(&tx).unwrap().remove(0);
        let (known, _) = known(&tx, &lineage.unwrap(), &name).unwrap().unwrap();
        run(&tx, &known);
        drop(tx);
        fs::remove_dir_all(&dir).unwrap();
    }
    fn put(tx: &Transaction<'_>, known: &Known, number: u64, one: &Checkpoint) {
        let columns = params![known.id, number as i64, one.as_bytes()];
        tx.execute(sql::ADD_CHECKPOINT, columns).unwrap();
    }
    /// Two entries name the same one, and each has its row. Only the last of them counts,
    /// and it does not stand there. So nobody has it, whichever row is read.
    #[test]
    fn a_row_belongs_to_the_last_entry_that_names_it() {
        with_rows("twice", |tx, known| {
            let (log, all) = chained("mine");
            for (i, again) in all.iter().enumerate() {
                let mut twice = log.clone();
                named(&mut twice, again, again.content.ticks);
                tx.execute("DELETE FROM knotrail_checkpoint", []).unwrap();
                for (number, digest) in marks(&twice) {
                    let one = all.iter().find(|one| one.digest() == digest).unwrap();
                    put(tx, known, number, one);
                }
                let mut old = twice.clone();
                let refused = all.iter().map(|one| searched(&mut old, one.clone()));
                let refused: Vec<bool> = refused.map(|done| done.is_err()).collect();
                assert!(refused.iter().enumerate().all(|(at, is)| *is == (at == i)));
                attach_all(tx, known, &mut twice).unwrap();
                assert_eq!(twice.checkpoints, old.checkpoints);
            }
        });
    }
    /// The first of many is found as fast as the last one, from the front and from the end.
    #[test]
    fn each_row_costs_the_same_wherever_its_entry_is() {
        with_rows("many", |tx, known| {
            let decoded = |most: u64| {
                let mut log = begun("long");
                for _ in 0..most {
                    let on = observed(&mut log, 0);
                    let one = made(on, None, 0, 1);
                    named(&mut log, &one, 1);
                    put(tx, known, on.0 + 1, &one);
                }
                let before = DECODED.get();
                attach_all(tx, known, &mut log).unwrap();
                assert_eq!(log.checkpoints.len() as u64, most);
                DECODED.get() - before
            };
            assert_eq!(decoded(40), 2 * decoded(20));
        });
    }
    #[test]
    fn an_entry_that_does_not_name_it_takes_no_checkpoint() {
        let (log, all) = chained("mine");
        for checkpoint in &all {
            let own = checkpoint.on.0 + 1;
            for at in (0..log.entries.len() as u64 + 2).chain([u64::MAX]) {
                let mut log = log.clone();
                let expected = if at == own {
                    Ok(())
                } else {
                    Err(Error::Missing)
                };
                assert_eq!(log.attach_to(at, checkpoint.clone()), expected, "{at}");
                assert_eq!(log.checkpoints.len(), usize::from(at == own));
            }
        }
    }
    /// Files that v0.9.0 wrote: every row is attached where the search put it.
    #[test]
    fn checkpoints_of_old_files_go_where_they_went() {
        let mut count = 0;
        for name in [
            "based", "evolved", "foreign", "refuted", "replaced", "vouched",
        ] {
            let dir = env::temp_dir().join(format!("knotrail-attach-{}-{name}", process::id()));
            fs::create_dir(&dir).unwrap();
            let file = dir.join("graph");
            fs::copy(format!("tests/data/{name}-0.9.0.db"), &file).unwrap();
            let lineage = Repository::open(&file, Durability::System).map(|repo| repo.lineage());
            let mut db = Connection::open(&file).unwrap();
            let tx = db.transaction().unwrap();
            for Listed { name, .. } in sessions::all(&tx).unwrap() {
                let lineage = lineage.as_ref().unwrap();
                let log = load(&tx, lineage, &name).unwrap().unwrap();
                let (known, _) = known(&tx, lineage, &name).unwrap().unwrap();
                let mut old = log.clone();
                old.checkpoints.clear();
                for (number, digest) in marks(&log) {
                    let bytes = find(&tx, &known, number).unwrap();
                    if let Some(Ok(one)) = bytes.map(|bytes| Checkpoint::read(bytes, digest)) {
                        _ = searched(&mut old, one);
                    }
                }
                assert_eq!(log.checkpoints, old.checkpoints, "{name}");
                count += log.checkpoints.len();
            }
            drop(tx);
            fs::remove_dir_all(&dir).unwrap();
        }
        assert!(count >= 6, "{count}");
    }
    /// Twice the checkpoints and twice the entries take twice the work, and not eight times.
    #[test]
    fn attaching_decodes_no_entry_that_is_no_checkpoint() {
        let decoded = |most: u64| {
            let (mut log, mut all) = (begun("long"), vec![]);
            for n in 0..most {
                let ticks = n % 100 + 1;
                let mut on = (0, [0; 32]);
                for _ in 0..10 {
                    on = observed(&mut log, ticks - 1);
                }
                let one = made(on, None, 0, ticks);
                named(&mut log, &one, ticks);
                all.push(one);
            }
            let last = last(&marks(&log));
            let before = DECODED.get();
            for one in all {
                log.attach_to(last[&one.digest()], one).unwrap();
            }
            assert_eq!(log.checkpoints.len() as u64, most);
            DECODED.get() - before
        };
        assert_eq!((decoded(20), decoded(40)), (40, 80));
    }
}
