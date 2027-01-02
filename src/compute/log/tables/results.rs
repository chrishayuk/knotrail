//! Results by cause, whichever sessions they hold in.
use super::{gate::Sound, sql};
use crate::{
    compute::{
        timeline::{Held, Identity, Kept},
        Codec, Topic, Wait,
    },
    ordered2::wire::{Reader, Writer},
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const RESULT: &[u8] = b"knotrail.result.4";
/// What a result takes besides its value: number, codec, kind, holders and three
/// pins.
const ENTRY: u64 = 3 * 8 + 1 + 3 * 32;
const VALUE: i64 = 0;
const PENDING: i64 = 1;

/// What a result takes with a value of this length.
pub(super) fn size_of(value: i64) -> u64 {
    ENTRY + value as u64
}
/// A result as it is stored, without its cause.
#[derive(PartialEq, Eq)]
pub(super) struct Bytes {
    kind: i64,
    identity: Pin,
    value: Vec<u8>,
    pub digest: Pin,
}
impl Bytes {
    /// `identity` names a value, if nothing asked for it before.
    pub fn of<C: Codec>(
        codec: &C,
        kept: &Kept<C::Value>,
        identity: impl Fn(&C::Value) -> Pin,
    ) -> Self {
        let (kind, identity, value) = match &kept.held {
            Held::Value {
                identity: is,
                value,
            } => (VALUE, is.named_by(&**value, identity), codec.encode(value)),
            Held::Pending(waits) => (PENDING, [0; 32], write_waits(waits)),
        };
        let mut bytes = Self {
            kind,
            identity,
            value,
            digest: [0; 32],
        };
        bytes.digest = bytes.sealed(&codec.version(), &kept.cause);
        bytes
    }
    /// It covers the codec, so that no other one reads it.
    fn sealed(&self, codec: &Pin, cause: &Pin) -> Pin {
        let h = Sha256::new_with_prefix(RESULT).chain_update(codec);
        let h = h.chain_update(cause).chain_update(self.kind.to_le_bytes());
        let h = h.chain_update(self.identity);
        h.chain_update(&self.value).finalize().into()
    }
    pub fn is_whole(&self, codec: &Pin, cause: &Pin) -> bool {
        self.sealed(codec, cause) == self.digest
    }
    /// Whether this is the same result, perhaps in other bytes: a codec may write one value
    /// in several ways, and the identity says what it is. What is awaited has no identity.
    pub fn says_what(&self, other: &Self) -> bool {
        let is_value = self.kind == VALUE && other.kind == VALUE;
        self == other || is_value && self.identity == other.identity
    }
    pub fn is_read_by<C: Codec>(&self, codec: &C) -> bool {
        self.kind == PENDING || codec.decode(&self.value).is_some()
    }
    pub fn size(&self) -> u64 {
        size_of(self.value.len() as i64)
    }
    /// None if it is damaged, or was written by another codec.
    fn read<C: Codec>(&self, codec: &C, cause: Pin) -> Option<Kept<C::Value>> {
        if !self.is_whole(&codec.version(), &cause) {
            return None;
        }
        let held = match self.kind {
            VALUE => Held::Value {
                identity: Identity::known(self.identity),
                value: Arc::new(codec.decode(&self.value)?),
            },
            PENDING => Held::Pending(read_waits(&self.value).ok()?),
            _ => return None,
        };
        Some(Kept {
            cause,
            held,
            seen: None,
        })
    }
    /// From four columns, of which this is the first.
    pub fn columns(r: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            kind: r.get(first)?,
            identity: r.get(first + 1)?,
            value: r.get(first + 2)?,
            digest: r.get(first + 3)?,
        })
    }
}
fn write_waits(waits: &[Wait]) -> Vec<u8> {
    let mut w = Writer::new();
    for wait in waits {
        match wait {
            Wait::Observation => w.byte(0),
            Wait::Use(id) => {
                w.byte(1);
                w.u64(*id);
            }
            Wait::Declaration => w.byte(2),
            Wait::Topic(topic) => {
                w.byte(3);
                w.raw(topic.as_bytes());
            }
        }
    }
    w.finish()
}
fn read_waits(bytes: &[u8]) -> Result<Arc<[Wait]>, Error> {
    let (mut r, mut waits) = (Reader::new(bytes), vec![]);
    while !r.is_empty() {
        waits.push(match r.byte()? {
            0 => Wait::Observation,
            1 => Wait::Use(r.u64()?),
            2 => Wait::Declaration,
            3 => Wait::Topic(Topic::saved(r.pin()?)),
            _ => return Err(Error::Invalid),
        });
    }
    Ok(waits.into())
}
/// A codec in the key of a result: the first eight bytes of its version. The cause
/// says nothing of the codec, so two codecs have a result each. If two versions
/// began alike, the digest, which covers all of the version, would tell them apart.
pub(super) fn number_of(codec: &Pin) -> i64 {
    i64::from_le_bytes(*codec.first_chunk().expect("a pin has more"))
}
pub(super) fn find(
    db: &Connection,
    codec: &Pin,
    cause: &Pin,
) -> rusqlite::Result<Option<(i64, Bytes)>> {
    let mut find = db.prepare_cached(sql::RESULT_OF)?;
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, Bytes::columns(r, 1)?));
    find.query_row(params![cause, number_of(codec)], row)
        .optional()
}
/// The result of a cause. None if there is none, and an error if it is damaged.
pub(in crate::compute) fn recall<C: Codec>(
    db: &Connection,
    codec: &C,
    cause: &Pin,
) -> Result<Option<Kept<C::Value>>, crate::ordered2::Failure> {
    let Some((_, bytes)) = find(db, &codec.version(), cause)? else {
        return Ok(None);
    };
    Ok(Some(bytes.read(codec, *cause).ok_or(Error::Invalid)?))
}
/// Every result: its number, its cause, the number of its codec and the rest.
pub(super) fn each(
    db: &Connection,
    mut with: impl FnMut(i64, Pin, i64, Bytes) -> Result<(), super::Failed>,
) -> Result<(), super::Failed> {
    let mut find = db.prepare_cached(sql::RESULTS)?;
    let mut rows = find.query([])?;
    while let Some(r) = rows.next()? {
        with(r.get(0)?, r.get(1)?, r.get(6)?, Bytes::columns(r, 2)?)?;
    }
    Ok(())
}
/// The result with a number. None if it is damaged or not found.
pub(super) fn numbered<C: Codec>(
    db: &Connection,
    codec: &C,
    number: i64,
) -> rusqlite::Result<Option<Kept<C::Value>>> {
    let mut find = db.prepare_cached(sql::RESULT)?;
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, Bytes::columns(r, 1)?));
    let found: Option<(Pin, Bytes)> = find.query_row([number], row).optional()?;
    Ok(found.and_then(|(cause, bytes)| bytes.read(codec, cause)))
}
pub(super) fn add(db: &Connection, codec: &Pin, cause: &Pin, new: &Bytes) -> rusqlite::Result<i64> {
    let mut add = db.prepare_cached(sql::ADD_RESULT)?;
    add.insert(params![
        cause,
        number_of(codec),
        new.kind,
        new.identity,
        new.value,
        new.digest
    ])
}
/// Put a whole result in the place of a damaged one of the same cause.
/// Returns how many rows that changed.
pub(super) fn replace(sound: &Sound<'_>, number: i64, new: &Bytes) -> rusqlite::Result<usize> {
    sound.set_result(params![
        number,
        new.kind,
        new.identity,
        new.value,
        new.digest
    ])
}
/// Drop the oldest result that holds at no tick. Returns its digest and size.
pub(super) fn drop_free(db: &Connection) -> rusqlite::Result<Option<(Pin, u64)>> {
    let mut drop = db.prepare_cached(sql::DROP_FREE)?;
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, size_of(r.get(1)?)));
    drop.query_row([], row).optional()
}
