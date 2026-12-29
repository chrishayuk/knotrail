//! One way over the log of a session, for whoever opens it and for whoever reads a part of
//! it again.
use super::{go_on, sql, Failed, SessionRow, Stop};
use crate::{
    compute::log::{entry::START, Entry, Unread},
    Pin,
};
use rusqlite::{params, Connection};

/// What an entry takes beside its bytes, for a limit.
const ROW: u64 = 40;

/// An entry that was found whole behind all before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::compute) struct Place {
    pub number: u64,
    pub digest: Pin,
}
/// Where a walk came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::compute) struct Walked {
    /// The last entry that it read. Another walk can go on from there.
    pub to: Place,
    /// Whether that is the last one of the log, as its session says, and none is behind it.
    pub is_end: bool,
}
/// Read the entries behind this one in their order, or all of them from the first one on.
/// The number, the digest and the content of each are checked behind the one before it.
/// Then the entry is handed on, and only its digest is kept here.
///
/// The one to begin behind is looked up too and has to be there with its digest. So if one
/// walk begins where another one ended, nothing can be missing between the two.
///
/// With a limit this stops behind the entry that reaches so many bytes, and reads at least
/// one. Whoever comes to the end learns whether the log ends there.
///
/// **What was handed on counts only if this does not fail.** Nothing at or behind a
/// damaged entry is handed on. If numbers are missing or out of order, that is refused first,
/// wherever it is. So this goes on to the end or to the limit after other damage.
pub(in crate::compute) fn walk(
    db: &Connection,
    session: i64,
    row: &SessionRow,
    from: Option<Place>,
    most: Option<u64>,
    stop: Stop<'_>,
    mut visit: impl FnMut(Entry),
) -> Result<Walked, Failed> {
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    let mut statement = db.prepare_cached(match from {
        None => sql::ENTRIES,
        Some(_) => sql::ENTRIES_FROM,
    })?;
    let mut rows = match from {
        None => statement.query_map([session], columns)?,
        Some(from) => statement.query_map(params![session, from.number as i64], columns)?,
    };
    let mut next = from.map_or(0, |from| from.number);
    let (mut to, mut read, mut damage) = (None::<Place>, 0, None::<Failed>);
    let most = most.map(|most| most.max(1));
    while next >= row.entries || most.is_none_or(|most| read < most) {
        let Some(found) = rows.next() else {
            if let Some(damage) = damage {
                return Err(damage);
            }
            let end = to.filter(|to| (next, to.digest) == (row.entries, row.last));
            let to = end.ok_or(Unread::Damaged { entry: next })?;
            return Ok(Walked { to, is_end: true });
        };
        go_on(stop)?;
        let (number, bytes, digest): (i64, Vec<u8>, Pin) = found?;
        if number != next as i64 || next >= row.entries {
            return Err(Unread::Damaged { entry: next }.into());
        }
        match (from, to) {
            (Some(from), None) if damage.is_none() => match from.digest == digest {
                // It was read by whoever stopped there.
                true => to = Some(from),
                false => damage = Some(Unread::Damaged { entry: next }.into()),
            },
            _ if damage.is_some() => {}
            _ => {
                read += ROW + bytes.len() as u64;
                let before = to.map_or(START, |to| to.digest);
                match Entry::read_behind(&before, next, bytes, digest) {
                    Ok(entry) => {
                        to = Some(Place {
                            number: next,
                            digest,
                        });
                        visit(entry);
                    }
                    Err(unread) => damage = Some(unread.into()),
                }
            }
        }
        next += 1;
    }
    match (damage, to) {
        (None, Some(to)) => Ok(Walked { to, is_end: false }),
        (damage, _) => Err(damage.unwrap_or(Unread::Damaged { entry: next }.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::log::{tables::create, Begin, Fact, Kind, Log, Subject};
    use crate::compute::ExecutionContract;
    use crate::ordered2::sum::Sum;
    use std::cell::Cell;

    const SESSION: i64 = 7;
    const LAST: u64 = 6;

    /// How a log was read before there was a walk: all of it, and then what it says.
    fn at_once(db: &Connection, row: &SessionRow, stop: Stop<'_>) -> Result<Log, Failed> {
        let mut statement = db.prepare(sql::ENTRIES)?;
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
        let (mut entries, mut next) = (vec![], 0);
        for found in statement.query_map([SESSION], columns)? {
            go_on(stop)?;
            let (number, bytes, digest): (i64, Vec<u8>, Pin) = found?;
            if number != next || next as u64 >= row.entries {
                return Err(Unread::Damaged { entry: next as u64 }.into());
            }
            entries.push((bytes, digest));
            next += 1;
        }
        let log = Log::read(entries)?;
        let last = log.last();
        if (last.number() + 1, last.digest()) != (row.entries, row.last) {
            let entry = last.number() + 1;
            return Err(Unread::Damaged { entry }.into());
        }
        Ok(log)
    }
    fn entries() -> Vec<Entry> {
        let contract = ExecutionContract {
            operations: [1; 32],
            codec: [2; 32],
            numerics: None,
        };
        let begin = Fact::<Vec<u8>>::Begin(Begin {
            lineage: [7; 32],
            subject: Subject::Session,
            name: "s".into(),
            contract,
        });
        let mut all = vec![Entry::seal(None, [0; 32], None, &begin)];
        for tick in 0..LAST {
            let values = vec![(1, vec![tick as u8; 30 * tick as usize])];
            let next = Entry::seal(all.last(), [0; 32], None, &Fact::Observe { tick, values });
            all.push(next);
        }
        all
    }
    fn row(all: &[Entry]) -> SessionRow {
        SessionRow {
            causes: 0,
            contract: ExecutionContract {
                operations: [1; 32],
                codec: [2; 32],
                numerics: None,
            },
            methods: None,
            entries: all.len() as u64,
            last: all[all.len() - 1].digest(),
            ticks: LAST,
            delay: 0,
            branch: None,
            commit: [0; 32],
            refuted: 0,
            index: None,
            sum: Sum::default(),
        }
    }
    /// Beside the log of another session on either side.
    fn file(all: &[Entry]) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        create(&tx).unwrap();
        for session in [SESSION - 1, SESSION, SESSION + 1] {
            all.iter()
                .for_each(|entry| super::super::add(&tx, session, entry).unwrap());
        }
        tx.commit().unwrap();
        db
    }
    fn never() -> bool {
        false
    }
    /// An entry with this content behind the one before it, as if somebody had sealed it.
    fn forged(all: &[Entry], number: usize, bytes: &[u8]) -> (Vec<u8>, Pin) {
        let digest = crate::compute::log::entry::digest(&all[number - 1].digest(), bytes);
        (bytes.to_vec(), digest)
    }
    /// What can be wrong with one entry.
    fn damages(all: &[Entry], n: usize) -> Vec<Vec<String>> {
        let at = |n: usize| format!("WHERE session={SESSION} AND number={n}");
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let set = |n: usize, (bytes, digest): (Vec<u8>, Pin)| {
            let (bytes, digest) = (hex(&bytes), hex(&digest));
            format!(
                "UPDATE knotrail_log SET entry=x'{bytes}',digest=x'{digest}' {}",
                at(n)
            )
        };
        let own = |n: usize| (all[n].as_bytes().to_vec(), all[n].digest());
        let mut out = vec![
            vec![format!("DELETE FROM knotrail_log {}", at(n))],
            vec![format!(
                "UPDATE knotrail_log SET digest=zeroblob(32) {}",
                at(n)
            )],
            vec![format!("UPDATE knotrail_log SET entry=x'00' {}", at(n))],
            vec![format!("UPDATE knotrail_log SET number=-1 {}", at(n))],
            vec![format!("UPDATE knotrail_log SET number=99 {}", at(n))],
        ];
        if n > 0 {
            out.push(vec![set(n, own(n - 1)), set(n - 1, own(n))]);
            // Kinds that nobody knows, that cannot be followed, and a second beginning.
            for kind in [200, Kind::Cut as u8, Kind::Begin as u8] {
                let mut bytes = own(n).0;
                bytes[8] = kind;
                out.push(vec![set(n, forged(all, n, &bytes))]);
            }
        }
        out
    }
    fn read(db: &Connection, row: &SessionRow) -> Result<Vec<Entry>, Failed> {
        let mut all = vec![];
        let walked = walk(db, SESSION, row, None, None, &never, |e| all.push(e))?;
        assert!(walked.is_end);
        assert_eq!(walked.to.number + 1, row.entries);
        Ok(all)
    }
    /// The same in pieces of so many bytes.
    fn in_pieces(db: &Connection, row: &SessionRow, most: u64) -> Result<Vec<Entry>, Failed> {
        let (mut all, mut from, mut pieces) = (vec![], None, 0);
        loop {
            let before = all.len();
            let walked = walk(db, SESSION, row, from, Some(most), &never, |e| all.push(e))?;
            pieces += 1;
            if walked.is_end {
                assert!(most > 1 || pieces >= row.entries);
                return Ok(all);
            }
            assert!(all.len() > before);
            from = Some(walked.to);
        }
    }
    fn said<T: PartialEq>(of: Result<T, Failed>) -> Result<T, String> {
        of.map_err(|failed| format!("{failed:?}"))
    }
    #[test]
    fn it_refuses_what_a_reader_of_everything_refuses_and_in_that_order() {
        let all = entries();
        let right = row(&all);
        let mut db = file(&all);
        assert_eq!(said(read(&db, &right)), Ok(all.clone()));
        let one: Vec<_> = (0..all.len()).flat_map(|n| damages(&all, n)).collect();
        let mut rows = vec![right.clone()];
        rows.extend([0, 1, LAST, LAST + 2].map(|entries| SessionRow {
            entries,
            ..right.clone()
        }));
        rows.push(SessionRow {
            last: [9; 32],
            ..right.clone()
        });
        let (mut refused, mut behind) = (0, 0);
        for (i, first) in one.iter().enumerate() {
            // Each alone, and with each other one.
            for second in [&vec![]].into_iter().chain(&one[i + 1..]) {
                let tx = db.transaction().unwrap();
                let done: rusqlite::Result<Vec<usize>> = first
                    .iter()
                    .chain(second)
                    .map(|damage| tx.execute(damage, []))
                    .collect();
                // Two can want the same number.
                if done.is_err() {
                    continue;
                }
                for row in &rows {
                    let is = at_once(&tx, row, &never).map(|log| log.entries().to_vec());
                    let is = said(is);
                    assert_eq!(said(read(&tx, row)), is, "{first:?} {second:?}");
                    for most in [0, 100, 300] {
                        let pieces = in_pieces(&tx, row, most);
                        assert_eq!(pieces.is_ok(), is.is_ok(), "{most} {first:?} {second:?}");
                    }
                    refused += u32::from(is.is_err());
                    // Nothing damaged was handed on, and all before it.
                    let mut seen = vec![];
                    _ = walk(&tx, SESSION, row, None, None, &never, |e| seen.push(e));
                    assert_eq!(seen, all[..seen.len()]);
                    behind += u32::from(is.is_err() && !seen.is_empty());
                }
            }
        }
        assert!(refused > 5_000 && behind > 1_000, "{refused} {behind}");
    }
    #[test]
    fn it_begins_only_behind_an_entry_that_is_there() {
        let all = entries();
        let (db, row) = (file(&all), row(&all));
        let from = |number: u64, digest| Some(Place { number, digest });
        let go = |from, most| {
            let mut seen = vec![];
            let walked = walk(&db, SESSION, &row, from, most, &never, |e| {
                seen.push(e.number())
            });
            said(walked).map(|walked| (walked.to.number, walked.is_end, seen))
        };
        let at = |n: u64| from(n, all[n as usize].digest());
        assert_eq!(go(at(2), Some(1)), Ok((3, false, vec![3])));
        assert_eq!(go(at(3), None), Ok((LAST, true, vec![4, 5, 6])));
        assert_eq!(go(at(LAST - 1), Some(1)), Ok((LAST, true, vec![LAST])));
        assert_eq!(go(at(LAST), Some(1)), Ok((LAST, true, vec![])));
        let refused = |entry| Err(format!("{:?}", Failed::from(Unread::Damaged { entry })));
        assert_eq!(go(from(2, all[3].digest()), Some(1)), refused(2));
        assert_eq!(go(from(LAST, all[3].digest()), None), refused(LAST));
        assert_eq!(go(from(LAST + 1, all[3].digest()), None), refused(LAST + 1));
    }
    /// Whoever stops it is asked before each entry, as before.
    #[test]
    fn it_can_be_stopped_before_each_entry() {
        let all = entries();
        let (db, row) = (file(&all), row(&all));
        for most in 0..=all.len() + 1 {
            let asked = |read: &dyn Fn(Stop<'_>) -> bool| {
                let count = Cell::new(0);
                let is_whole = read(&|| {
                    count.set(count.get() + 1);
                    count.get() > most
                });
                (is_whole, count.get())
            };
            let new = asked(&|stop| walk(&db, SESSION, &row, None, None, stop, drop).is_ok());
            assert_eq!(new, asked(&|stop| at_once(&db, &row, stop).is_ok()));
        }
    }
}
