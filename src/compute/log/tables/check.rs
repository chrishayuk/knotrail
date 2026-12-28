//! Whether all that was saved of sessions is whole, without a codec and without operations.
use super::{known, named_in, placed, sql, ticks, whole, Failed, Known, Log, SessionRow, Sum};
use crate::{
    ordered2::sessions::{self, Listed},
    Pin,
};
use rusqlite::Transaction;

/// Compare the log of a session with the digests in it and with the row of the session, and
/// the rows of all its ticks with the log. Returns the log and the commits that all of these
/// name.
pub(super) fn evidence(
    tx: &Transaction<'_>,
    known: &Known,
    row: &SessionRow,
) -> Result<(Log, Vec<Pin>), Failed> {
    let (log, changes) = whole(tx, known.id, row, &|| false)?;
    let mut named = named_in(&log)?;
    if log.refuted()? != row.refuted {
        return Err(Failed::Session);
    }
    let mut sum = Sum::default();
    for tick in 0..row.ticks {
        let (is, digest) = ticks::find(tx, known, tick)?.ok_or(Failed::Tick(tick))?;
        let observed = changes.observed.get(&tick).ok_or(Failed::Session)?;
        if changes.row(tick, *observed, |_| Some(is.commit))? != is {
            return Err(Failed::Tick(tick));
        }
        named.push(is.commit);
        sum.add(&digest);
    }
    // Also those that stand where no search finds them.
    let count: i64 = tx.query_row(sql::ALL_TICKS, [known.id], |r| r.get(0))?;
    let is_all = count as u64 == row.ticks && row.ticks == changes.observed.len() as u64;
    match sum == row.sum && is_all {
        true => Ok((log, named)),
        false => Err(Failed::Ticks),
    }
}
/// Check every session of a file, and ask for every commit that one names whether it is
/// there. The first that is not whole is refused, with its name if it has one.
///
/// Rows that belong to no session are refused too, since a session was lost with them.
/// Results are not looked at: no answer depends on them.
pub(crate) fn check_all(
    tx: &Transaction<'_>,
    lineage: &Pin,
    has: &dyn Fn(&Pin) -> Result<bool, Failed>,
) -> Result<(), (Option<String>, Failed)> {
    let nobody = |e: rusqlite::Error| (None, Failed::from(e));
    let all = sessions::all(tx).map_err(|e| (None, Failed::from(e)))?;
    let (mut entries, mut ticks) = (0, 0);
    for Listed { name, .. } in all {
        let checked = || {
            let (known, row) = known(tx, lineage, &name)?.ok_or(Failed::Session)?;
            for commit in evidence(tx, &known, &row)?.1 {
                if !has(&commit)? {
                    return Err(Failed::Unpublished(commit));
                }
            }
            Ok((row.entries, row.ticks))
        };
        let counted = checked().map_err(|why| (Some(name.clone()), why))?;
        (entries, ticks) = (entries + counted.0, ticks + counted.1);
    }
    for (all, counted) in [(sql::EVERY_ENTRY, entries), (sql::EVERY_TICK, ticks)] {
        let count: i64 = tx.query_row(all, [], |r| r.get(0)).map_err(nobody)?;
        if count as u64 != counted {
            return Err((None, Failed::Session));
        }
    }
    Ok(())
}
/// Compare the saved results of every session with their digests and with what was counted.
/// The first session of which they do not hold is refused, with its name.
///
/// A session of which nothing is saved passes, as after `Sessions::forget_results` or in a
/// recovered repository. Only time is lost with them.
pub(crate) fn check_results(
    tx: &Transaction<'_>,
    lineage: &Pin,
) -> Result<(), (Option<String>, Failed)> {
    let all = sessions::all(tx).map_err(|e| (None, Failed::from(e)))?;
    for Listed { name, .. } in all {
        let checked = || {
            let (known, row) = known(tx, lineage, &name)?.ok_or(Failed::Session)?;
            let has_none = tx.query_row(sql::HAS_NO_RESULTS, [known.id], |r| r.get(0))?;
            match has_none || placed::compare(tx, &known, &row.contract.codec)? {
                true => Ok(()),
                false => Err(Failed::Derived),
            }
        };
        checked().map_err(|why| (Some(name.clone()), why))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::check_all;
    use crate::{
        compute::{
            log::{tables::Failed, Unread},
            Call, Codec, Operations, Options, Session, Sessions,
        },
        ordered2::{commit, Body, Damage, Durability, Edit, Failure, Graph, Repository, Store},
        pin, Pin,
    };
    use rusqlite::Connection;
    use std::{env, fs, process, sync::Arc};

    struct Given;
    impl Operations for Given {
        type Value = u64;
        type Error = ();
        fn version(&self) -> Pin {
            [1; 32]
        }
        fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
            Ok(call.observed.copied().unwrap_or(0))
        }
        fn identity(&self, value: &u64) -> Pin {
            pin(&value.to_le_bytes())
        }
    }
    struct Bytes;
    impl Codec for Bytes {
        type Value = u64;
        fn version(&self) -> Pin {
            [2; 32]
        }
        fn encode(&self, value: &u64) -> Vec<u8> {
            value.to_le_bytes().to_vec()
        }
        fn decode(&self, bytes: &[u8]) -> Option<u64> {
            Some(u64::from_le_bytes(bytes.try_into().ok()?))
        }
    }
    #[test]
    fn whatever_is_not_whole_is_refused_with_the_name_of_its_session() {
        let dir = env::temp_dir().join(format!("knotrail-check-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let put = Edit::PutNode(1, Body::new("Given", 1, &[]).unwrap());
        let first = commit(&store, &[], &[put]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
        for name in ["one", "two"] {
            let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
            for value in 0..3 {
                session.observe(&graph, [(1, value)]).unwrap();
            }
            sessions.save(&mut repo, name, &mut session).unwrap();
        }
        let lineage = repo.lineage();
        let mut db = Connection::open(&file).unwrap();
        db.pragma_update(None, "ignore_check_constraints", true)
            .unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        let mut after = |damage: &str, has: bool| {
            let tx = db.transaction().unwrap();
            tx.execute_batch(damage).unwrap();
            check_all(&tx, &lineage, &|commit| Ok(has && *commit == first))
        };
        after("", true).unwrap();
        // Results are none of its business.
        after(
            "DELETE FROM knotrail_placed; DELETE FROM knotrail_result",
            true,
        )
        .unwrap();

        let of = |found: Result<(), (Option<String>, Failed)>| {
            let (name, why) = found.unwrap_err();
            (name.unwrap_or_default(), why)
        };
        let (name, why) = of(after("", false));
        assert!(name == "one" && matches!(why, Failed::Unpublished(is) if is == first));
        for damage in [
            "UPDATE knotrail_log SET entry=zeroblob(length(entry)) WHERE session=2 AND number=1",
            "UPDATE knotrail_log SET digest=zeroblob(32) WHERE session=2 AND number=1",
            "DELETE FROM knotrail_log WHERE session=2 AND number=1",
        ] {
            let (name, why) = of(after(damage, true));
            let is_named = matches!(why, Failed::Unread(Unread::Damaged { entry: 1 }));
            assert!(name == "two" && is_named, "{damage}: {name} {why:?}");
        }
        let (name, why) = of(after(
            "DELETE FROM knotrail_tick WHERE session=2 AND tick=1",
            true,
        ));
        assert!(name == "two" && matches!(why, Failed::Tick(1)), "{why:?}");
        // The repository says what its list of sessions has to hold.
        for damage in [
            "UPDATE knotrail_session SET digest=zeroblob(32) WHERE id=2",
            "DELETE FROM knotrail_session WHERE id=2",
        ] {
            let (name, why) = of(after(damage, true));
            let is_named = matches!(why, Failed::Store(Failure::Damaged(Damage::Sessions)));
            assert!(name.is_empty() && is_named, "{why:?}");
        }
        // Rows of which nobody says whose they are.
        for (table, columns) in [("log", "7,number,entry"), ("tick", "7,tick,content")] {
            let more = format!(
                "INSERT INTO knotrail_{table} SELECT {columns},digest FROM knotrail_{table}
                 WHERE session=2"
            );
            let (name, why) = of(after(&more, true));
            assert!(name.is_empty() && matches!(why, Failed::Session), "{why:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
