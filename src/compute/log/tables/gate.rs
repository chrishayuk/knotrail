//! The one way to delete or rewrite rows because something was found to be damaged.
//!
//! SQLite gives back every page that a tree names, also one that belongs to another tree.
//! So from the moment that damage is noticed, nothing more is dropped or written over
//! before the whole file was checked, and nothing is committed before it was checked
//! again. The statements for that are here, and each asks for [`Sound`], which only that
//! check hands out. What a healthy save deletes, such as rows that end and results that
//! no longer fit, does not come through here.
//!
//! So the compiler holds that `Ledger::clear_span` drops a damaged row, and `Ledger::open`
//! all counts, only behind the gate. No test does: no damage is known where dropping them
//! without it does harm.
//!
//! In a repository both checks also compare its branches, notes and sessions with the
//! [seal], and the second one everything else that a repair must not touch with what the
//! first one saw. SQLite does not know what these lists have to hold.
//!
//! Healthy saves share some statements with repairs, and there the compiler can hold only
//! what takes [`Sound`] as an argument. Two places open the gate first and rely on that:
//!
//! - `Ledger::clear_all` drops the rows of a session also if they are not as counted. Held
//!   by `rows_that_do_not_fit_are_not_dropped_from_a_damaged_file`.
//! - `Ledger::write` counts everybody again after a count was lost, which `Ledger::read`
//!   noticed. Held by `a_lost_count_is_not_written_into_a_damaged_file`.
use super::{
    whole::{check, Found},
    Failed,
};
use crate::{
    ordered2::{seal, Damage, Failure},
    Pin,
};
use rusqlite::{params, Params, Transaction};
use std::cell::Cell;

/// Drops everything that can be made again from the logs, but the rows of ticks. Without
/// a condition SQLite clears a tree without a search in it, so its order does not matter.
const FORGET: &str = "DELETE FROM knotrail_placed; DELETE FROM knotrail_result;
    DELETE FROM knotrail_derived;";
const FORGET_TALLIES: &str = "DELETE FROM knotrail_derived";
/// Rows of ticks as they stand in the table.
const ALL_TICKS: &str = "SELECT session,tick,content,digest FROM knotrail_tick NOT INDEXED";
const FORGET_TICKS: &str = "DELETE FROM knotrail_tick";
const KEEP_TICK: &str = "INSERT INTO knotrail_tick(session,tick,content,digest)
     VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING";
const DROP_TICKS: &str = "DELETE FROM knotrail_tick WHERE session=?1";
/// Puts a whole result in the place of a damaged one.
const SET_RESULT: &str =
    "UPDATE knotrail_result SET kind=?2,identity=?3,value=?4,digest=?5 WHERE number=?1";
/// Count again how many rows hold each result.
const HOLD_AGAIN: &str = "UPDATE knotrail_result SET holders=0 WHERE holders<>0;
    UPDATE knotrail_result SET holders=p.n FROM
    (SELECT result,count(*) AS n FROM knotrail_placed GROUP BY result) p
    WHERE p.result=number;";

/// What a transaction knows when it begins.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::compute) enum Start {
    /// Nobody noticed damage. The check runs only if somebody does.
    Healthy,
    /// The tables of results contradicted themselves. They are dropped if they still do.
    Damaged,
    /// They are dropped whatever they say.
    Forget,
}
/// Stands before every repair in a transaction.
pub(in crate::compute) struct Gate<'t> {
    tx: &'t Transaction<'t>,
    is_open: Cell<bool>,
    /// See [`seal::standing`], from when it was opened.
    standing: Cell<Option<Pin>>,
}
/// The whole file was checked, and every tree has its own pages and is in order.
pub(super) struct Sound<'g>(&'g Transaction<'g>);

/// Do this in a transaction and check the file again if anything was repaired. There is no
/// other way to a [`Gate`], so nobody can leave out the second check.
pub(in crate::compute) fn guarded<T>(
    tx: &Transaction<'_>,
    start: Start,
    act: impl FnOnce(&Gate<'_>) -> Result<T, Failed>,
) -> Result<T, Failed> {
    let gate = Gate {
        tx,
        is_open: Cell::new(false),
        standing: Cell::new(None),
    };
    if start != Start::Healthy {
        gate.repair(start)?;
    }
    let done = act(&gate)?;
    if gate.is_open.get() {
        let left = check(tx)?;
        if !left.is_clean() {
            return Err(refused(&left));
        }
        if seal::standing(tx)? != gate.standing.get() {
            return Err(Failure::Damaged(Damage::Repository).into());
        }
    }
    Ok(done)
}
fn refused(found: &Found) -> Failed {
    match (found.beyond().or(found.ticks.as_ref()), &found.derived) {
        (Some(said), _) => Failed::File(said.clone()),
        (None, _) => Failed::Derived,
    }
}
impl<'t> Gate<'t> {
    pub fn tx(&self) -> &'t Transaction<'t> {
        self.tx
    }
    /// Whether damage was noticed already.
    pub(super) fn is_open(&self) -> bool {
        self.is_open.get()
    }
    /// Ask to repair something, because damage was noticed. The first time this reads the
    /// whole file. Refused as [`Failed::File`] if anything is damaged that cannot be made
    /// again in place, and as [`Failed::Derived`] if the tables of results are. Then
    /// whoever saves begins again and drops them first.
    pub(super) fn open(&self) -> Result<Sound<'_>, Failed> {
        if !self.is_open.get() {
            self.repair(Start::Healthy)?;
        }
        Ok(Sound(self.tx))
    }
    fn repair(&self, start: Start) -> Result<(), Failed> {
        let found = check(self.tx)?;
        if let Some(said) = found.beyond() {
            return Err(Failed::File(said.clone()));
        }
        self.standing.set(seal::standing(self.tx)?);
        let sound = Sound(self.tx);
        match (start, &found.derived) {
            (Start::Healthy, Some(_)) => return Err(Failed::Derived),
            (Start::Forget, _) | (Start::Damaged, Some(_)) => sound.forget_results()?,
            _ => {}
        }
        if found.ticks.is_some() {
            sound.sort_ticks()?;
        }
        self.is_open.set(true);
        Ok(())
    }
}
impl Sound<'_> {
    /// Returns how many results that changed.
    pub fn set_result(&self, result: impl Params) -> rusqlite::Result<usize> {
        self.0.prepare_cached(SET_RESULT)?.execute(result)
    }
    pub fn forget_results(&self) -> Result<(), Failed> {
        Ok(self.0.execute_batch(FORGET)?)
    }
    pub fn forget_tallies(&self) -> Result<(), Failed> {
        Ok(self.0.execute_batch(FORGET_TALLIES)?)
    }
    pub fn hold_again(&self) -> Result<(), Failed> {
        Ok(self.0.execute_batch(HOLD_AGAIN)?)
    }
    /// Drop the rows of all ticks of a session.
    pub fn drop_ticks(&self, session: i64) -> Result<(), Failed> {
        self.0.execute(DROP_TICKS, params![session])?;
        Ok(())
    }
    /// Put the rows of all ticks in order. What they say is checked by whoever reads them.
    fn sort_ticks(&self) -> Result<(), Failed> {
        let rows = {
            let mut find = self.0.prepare(ALL_TICKS)?;
            let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
            let rows = find.query_map([], columns)?;
            rows.collect::<rusqlite::Result<Vec<(i64, i64, Vec<u8>, Pin)>>>()?
        };
        self.0.execute_batch(FORGET_TICKS)?;
        let mut keep = self.0.prepare(KEEP_TICK)?;
        for (session, tick, content, digest) in rows {
            keep.execute(params![session, tick, content, digest])?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::{guarded, Gate, Start};
    use crate::compute::tables::{create, Failed, Ledger};
    use crate::ordered2::{commit, Damage, Durability, Failure, Note, Repository, Store};
    use rusqlite::{Connection, Transaction};
    use std::{env, fs, process};

    /// SQLite says of this row that it breaks a condition of its table.
    fn hurt(tx: &Transaction<'_>) {
        let row = "PRAGMA ignore_check_constraints=1;
            INSERT INTO knotrail_session(name,format,digest,content) VALUES('a',4,x'00',x'00');
            PRAGMA ignore_check_constraints=0;";
        tx.execute_batch(row).unwrap();
    }
    fn file() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        create(&tx).unwrap();
        let tally = "INSERT INTO knotrail_derived VALUES(0,0,0,zeroblob(32),0,0,zeroblob(32))";
        tx.execute(tally, []).unwrap();
        tx.commit().unwrap();
        db
    }
    fn count(tx: &Transaction<'_>, table: &str) -> i64 {
        let count = format!("SELECT count(*) FROM {table}");
        tx.query_row(&count, [], |r| r.get(0)).unwrap()
    }
    /// SQLite finds nothing wrong with a list that lacks a row.
    #[test]
    fn a_repair_is_refused_if_a_list_of_the_repository_is_not_as_sealed() {
        let dir = env::temp_dir().join(format!("knotrail-gate-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let mut repo = Repository::create(&dir.join("graph"), Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &[]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let note = Note {
            kind: "why".into(),
            data: vec![1],
        };
        repo.add_notes(&[note]).unwrap();
        let mut db = Connection::open(dir.join("graph")).unwrap();
        let tx = db.transaction().unwrap();
        create(&tx).unwrap();
        tx.commit().unwrap();
        for (damage, part) in [
            ("DELETE FROM knotrail_head", Damage::Branches),
            ("DELETE FROM knotrail_note", Damage::Notes),
            (
                "UPDATE knotrail_sum SET rows=1 WHERE part='sessions'",
                Damage::Sessions,
            ),
            (
                "UPDATE knotrail_meta SET lineage=zeroblob(32)",
                Damage::Repository,
            ),
            (
                "INSERT INTO knotrail_pack VALUES(zeroblob(32),1,1)",
                Damage::Repository,
            ),
        ] {
            for start in [Start::Healthy, Start::Forget] {
                let tx = db.transaction().unwrap();
                let done = guarded(&tx, start, |gate| {
                    gate.open()?;
                    Ok(tx.execute_batch(damage)?)
                });
                let is =
                    |done| matches!(done, Err(Failed::Store(Failure::Damaged(is))) if is == part);
                assert!(is(done), "{damage}");
                // Before the first drop, unless only the digest of the file shows it.
                if part != Damage::Repository {
                    let done = guarded(&tx, start, |gate| gate.open().map(drop));
                    assert!(is(done), "{damage}");
                }
            }
        }
        let tx = db.transaction().unwrap();
        guarded(&tx, Start::Forget, |_| Ok(())).unwrap();
        drop(tx);
        drop((db, repo));
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn a_repair_is_refused_if_the_file_is_damaged_after_it() {
        let mut db = file();
        for start in [Start::Healthy, Start::Damaged, Start::Forget] {
            let tx = db.transaction().unwrap();
            let done = guarded(&tx, start, |gate| {
                gate.open()?.forget_tallies()?;
                hurt(&tx);
                Ok(())
            });
            assert!(matches!(done, Err(Failed::File(_))), "{done:?}");
        }
        // Whoever is refused rolls back.
        let tx = db.transaction().unwrap();
        assert_eq!(count(&tx, "knotrail_session"), 0);
        assert_eq!(count(&tx, "knotrail_derived"), 1);
        guarded(&tx, Start::Forget, |_| Ok(())).unwrap();
        assert_eq!(count(&tx, "knotrail_derived"), 0);
    }
    #[test]
    fn nothing_is_repaired_if_something_else_is_damaged() {
        let mut db = file();
        let tx = db.transaction().unwrap();
        hurt(&tx);
        let open = |gate: &Gate<'_>| gate.open()?.forget_tallies();
        for start in [Start::Healthy, Start::Damaged, Start::Forget] {
            let done = guarded(&tx, start, open);
            assert!(matches!(done, Err(Failed::File(_))), "{done:?}");
            assert_eq!(count(&tx, "knotrail_derived"), 1);
        }
    }
    #[test]
    fn a_lost_count_is_not_written_into_a_damaged_file() {
        let mut db = file();
        let tx = db.transaction().unwrap();
        hurt(&tx);
        let done = guarded(&tx, Start::Healthy, |gate| Ledger::open(gate)?.close());
        assert!(matches!(done, Err(Failed::File(_))), "{done:?}");
        let turn = "SELECT count(*) FROM knotrail_derived WHERE digest=zeroblob(32)";
        assert_eq!(tx.query_row(turn, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
    #[test]
    fn rows_that_do_not_fit_are_not_dropped_from_a_damaged_file() {
        let mut db = file();
        let tx = db.transaction().unwrap();
        // This counts all that is there, so nothing is lost any more.
        guarded(&tx, Start::Healthy, |gate| Ledger::open(gate)?.close()).unwrap();
        let row = "INSERT INTO knotrail_placed VALUES(5,1,0,9,NULL,zeroblob(32),1)";
        tx.execute(row, []).unwrap();
        hurt(&tx);
        let done = guarded(&tx, Start::Healthy, |gate| {
            let mut ledger = Ledger::open(gate)?;
            ledger.clear_all(5)?;
            ledger.close()
        });
        assert!(matches!(done, Err(Failed::File(_))), "{done:?}");
        assert_eq!(count(&tx, "knotrail_placed"), 1);
    }
    #[test]
    fn a_healthy_save_does_not_read_the_whole_file() {
        let mut db = file();
        let tx = db.transaction().unwrap();
        hurt(&tx);
        guarded(&tx, Start::Healthy, |_| Ok(())).unwrap();
    }
}
