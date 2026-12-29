//! Where a corrected evolution comes from, behind what its row says of doubt.
//!
//! It has a digest of its own, over its length, the first entry of the corrected one and all
//! that it says. So it holds whatever becomes of the rest of the row, and it says nothing
//! about whether graphs can be trusted. See `docs/doubted-learning.md`, point L6a.
use super::{
    doubt::{self, Recovery},
    known, sql, Failed,
};
use crate::{
    compute::{Misplaced, NoPlace, Supply},
    ordered2::wire::{Reader, Writer},
    Error, Pin,
};
use rusqlite::{Connection, Transaction};
use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"knotrail.origin.1";

/// The evolution whose evidence another one began from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::compute) struct Source {
    /// The digest of the first entry of its log.
    pub begin: Pin,
    /// The last entry that it had then, and its digest.
    pub last: (u64, Pin),
    pub left_out: Vec<Misplaced>,
}
impl Source {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(&self.begin);
        w.u64(self.last.0);
        w.raw(&self.last.1);
        for one in &self.left_out {
            w.u64(one.tick);
            w.u64(one.node);
            w.byte(match one.supply {
                Supply::Observation => 0,
                Supply::Replacement => 1,
            });
            w.byte(match one.reason {
                NoPlace::NoOccurrence => 0,
            });
        }
        w.finish()
    }
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let (begin, last) = (r.pin()?, (r.u64()?, r.pin()?));
        let mut left_out = vec![];
        while !r.is_empty() {
            left_out.push(Misplaced {
                tick: r.u64()?,
                node: r.u64()?,
                supply: match r.byte()? {
                    0 => Supply::Observation,
                    1 => Supply::Replacement,
                    _ => return Err(Error::Invalid),
                },
                reason: match r.byte()? {
                    0 => NoPlace::NoOccurrence,
                    _ => return Err(Error::Invalid),
                },
            });
        }
        Ok(Self {
            begin,
            last,
            left_out,
        })
    }
    /// What goes behind the rest of the row of the session that begins with this entry.
    fn sealed(&self, owner: &Pin) -> Vec<u8> {
        let (mut w, bytes) = (Writer::new(), self.write());
        w.blob(&bytes);
        w.raw(&seal_of(owner, &bytes));
        w.finish()
    }
}
fn seal_of(owner: &Pin, bytes: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    let h = h.chain_update(owner);
    let h = h.chain_update((bytes.len() as u64).to_le_bytes());
    h.chain_update(bytes).finalize().into()
}
/// What a row says of an origin.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::compute) enum Traced {
    /// There is no row, or it is whole and names none.
    Nothing,
    /// There is a row, and nobody can tell whether it named one.
    Damaged,
    Source(Source),
}
fn found(tx: &Connection, owner: &Pin) -> Result<Traced, Failed> {
    let Some((content, is_whole)) = doubt::any_row(tx, owner)? else {
        return Ok(Traced::Nothing);
    };
    Ok(match behind(&content, owner) {
        Ok(Some(source)) => Traced::Source(source),
        Ok(None) if is_whole => Traced::Nothing,
        _ => Traced::Damaged,
    })
}
fn behind(content: &[u8], owner: &Pin) -> Result<Option<Source>, Error> {
    let mut r = Reader::new(content);
    Recovery::read(&mut r)?;
    if r.is_empty() {
        return Ok(None);
    }
    let (bytes, seal) = (r.blob()?, r.pin()?);
    r.finish()?;
    if seal_of(owner, bytes) != seal {
        return Err(Error::Damaged);
    }
    Source::read(bytes).map(Some)
}
/// What a row that is written again has to carry on, or else what the session itself knows.
pub(super) fn carried(
    tx: &Connection,
    owner: &Pin,
    own: Option<&Source>,
) -> Result<Vec<u8>, Failed> {
    let source = match found(tx, owner)? {
        Traced::Source(source) => Some(source),
        _ => own.cloned(),
    };
    Ok(source.map_or(vec![], |source| source.sealed(owner)))
}
/// Keep the origin of a session that nothing vouches for. Its row then says so.
pub(super) fn keep(tx: &Transaction<'_>, owner: &Pin, own: &Source) -> Result<(), Failed> {
    match found(tx, owner)? {
        Traced::Source(_) => Ok(()),
        _ => {
            let content = [Recovery::none(), own.sealed(owner)].concat();
            doubt::set_row(tx, owner, &content)
        }
    }
}
/// Carry every origin that can still be read over from a file whose table is damaged. For the
/// others the branch remains.
pub(super) fn rescue(tx: &Transaction<'_>, damaged: &Connection) -> Result<(), Failed> {
    let mut statement = tx.prepare(sql::SESSIONS_WITH_BEGIN)?;
    let owners = statement.query_map([], |r| r.get::<_, Option<Pin>>(3))?;
    for owner in owners.collect::<Result<Vec<_>, _>>()?.iter().flatten() {
        if let Some(Traced::Source(source)) = doubt::if_readable(found(damaged, owner))? {
            keep(tx, owner, &source)?;
        }
    }
    Ok(())
}
/// The digest of the first entry of a saved session, and what its row says of an origin.
pub(in crate::compute) fn origin(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
) -> Result<(Pin, Traced), Failed> {
    let (known, _) = known(tx, lineage, name)?.ok_or(Error::Missing)?;
    let found = doubt::if_readable(found(tx, &known.begin))?;
    Ok((known.begin, found.unwrap_or(Traced::Damaged)))
}
/// The name of the session whose log begins with this entry, if it is here.
pub(in crate::compute) fn begun_by(tx: &Connection, begin: &Pin) -> Result<Option<String>, Failed> {
    let mut statement = tx.prepare_cached(sql::SESSIONS_WITH_BEGIN)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, Option<Pin>>(3)?.as_ref() == Some(begin) {
            return Ok(Some(row.get(1)?));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Pin = [1; 32];

    fn source() -> Source {
        let one = |tick, supply| Misplaced {
            tick,
            node: 7,
            supply,
            reason: NoPlace::NoOccurrence,
        };
        Source {
            begin: [2; 32],
            last: (9, [3; 32]),
            left_out: vec![one(1, Supply::Observation), one(4, Supply::Replacement)],
        }
    }
    fn row() -> Vec<u8> {
        [Recovery::none(), source().sealed(&OWNER)].concat()
    }
    #[test]
    fn it_is_read_as_it_was_written_and_only_for_its_owner() {
        assert_eq!(behind(&row(), &OWNER), Ok(Some(source())));
        assert_eq!(behind(&row(), &[4; 32]), Err(Error::Damaged));
        assert_eq!(behind(&Recovery::none(), &OWNER), Ok(None));
    }
    /// What is behind the recovery part covers itself, its length included.
    #[test]
    fn no_changed_or_cut_byte_goes_unnoticed() {
        let whole = row();
        let start = Recovery::none().len();
        for at in start..whole.len() {
            let mut bytes = whole.clone();
            bytes[at] ^= 1;
            assert!(behind(&bytes, &OWNER).is_err(), "{at}");
            // Cut where it begins, only the digest of the row tells.
            assert!(at == start || behind(&whole[..at], &OWNER).is_err(), "{at}");
        }
    }
}
