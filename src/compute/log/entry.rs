//! One entry of a log as bytes.
use super::checkpoint::Receipt;
#[cfg(feature = "sqlite")]
use crate::compute::evidence::Filed;
use crate::{
    compute::{ExecutionContract, Work},
    ordered2::wire::{Reader, Writer},
    Error, Hex, Id, Pin,
};
use sha2::{Digest, Sha256};
use std::{error, fmt};

#[cfg(test)]
thread_local! {
    /// How many entries this thread has decoded.
    pub(super) static DECODED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Leads the digest of every entry. The number is that of the session format.
const DOMAIN: &[u8] = b"knotrail.log.4";
/// Stands for the digest before the first entry.
pub(super) const START: Pin = [0; 32];

/// What an entry says. The numbers are those in the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
#[non_exhaustive]
pub enum Kind {
    /// See [`Fact::Begin`].
    Begin = 1,
    /// See [`Fact::Observe`].
    Observe = 2,
    /// See [`Fact::ObserveLate`].
    ObserveLate = 3,
    /// See [`Fact::Replace`].
    Replace = 4,
    /// See [`Fact::Withdraw`].
    Withdraw = 5,
    /// See [`Fact::Reinstate`].
    Reinstate = 6,
    /// See [`Fact::Revise`].
    Revise = 7,
    /// See [`Fact::Rebase`].
    Rebase = 8,
    /// See [`Fact::Contract`].
    Contract = 9,
    /// See [`Fact::Checkpoint`].
    Checkpoint = 10,
    /// See [`Fact::Verified`].
    Verified = 11,
    /// Reserved. Nothing writes it yet, and its content is not defined.
    Cut = 12,
}
impl Kind {
    const ALL: [Self; 12] = [
        Self::Begin,
        Self::Observe,
        Self::ObserveLate,
        Self::Replace,
        Self::Withdraw,
        Self::Reinstate,
        Self::Revise,
        Self::Rebase,
        Self::Contract,
        Self::Checkpoint,
        Self::Verified,
        Self::Cut,
    ];
    fn of(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| *kind as u8 == byte)
    }
}
/// What a log makes again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Subject {
    /// A [`Session`](crate::compute::Session). The caller chose every graph.
    Session = 0,
    /// An [`Evolution`](crate::compute::Evolution), which learned its graphs.
    Evolution = 1,
}
/// Whose log it is. The commit of the first entry is where the session began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begin {
    /// Names the repository and its copies.
    pub lineage: Pin,
    /// Whether it is that of a session or of an evolution.
    pub subject: Subject,
    /// The name of the session.
    pub name: String,
    /// The consumer's code.
    pub contract: ExecutionContract,
}
/// What one entry says, with values as `T`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fact<T> {
    /// Always the first, and only there.
    Begin(Begin),
    /// The next tick and what was observed at it.
    Observe {
        /// Its number, which counts from zero.
        tick: u64,
        /// By ascending occurrence, each at most once.
        values: Vec<(Id, T)>,
    },
    /// A value for an occurrence that had none at a tick that was there. No
    /// call makes this yet.
    ObserveLate {
        /// The tick.
        tick: u64,
        /// The occurrence.
        node: Id,
        /// What was observed.
        value: T,
    },
    /// A value in place of a result, or None to restore the result.
    Replace {
        /// The tick.
        tick: u64,
        /// The occurrence.
        node: Id,
        /// What stands there from now on.
        value: Option<T>,
    },
    /// An observation that no longer counts.
    Withdraw {
        /// The tick.
        tick: u64,
        /// The occurrence.
        node: Id,
    },
    /// An observation that counts again.
    Reinstate {
        /// The tick.
        tick: u64,
        /// The occurrence.
        node: Id,
    },
    /// Another commit for the ticks of a session, which is the one that the
    /// entry names.
    Revise {
        /// The first tick that runs on it. Zero means all of them.
        from: u64,
        /// Something that the caller keeps and that explains it.
        reason: Option<Pin>,
    },
    /// Another commit for an evolution to start from. The entry names what was
    /// learned from it.
    Rebase {
        /// That commit.
        base: Pin,
    },
    /// The contract that holds from here on. No call makes this yet.
    Contract(ExecutionContract),
    /// A checkpoint of what the entries before this one led to.
    Checkpoint {
        /// Its digest.
        checkpoint: Pin,
        /// Number of ticks before it.
        ticks: u64,
    },
    /// Somebody verified a checkpoint.
    Verified(Receipt),
}
impl<T> Fact<T> {
    pub(super) fn kind(&self) -> Kind {
        match self {
            Self::Begin(_) => Kind::Begin,
            Self::Observe { .. } => Kind::Observe,
            Self::ObserveLate { .. } => Kind::ObserveLate,
            Self::Replace { .. } => Kind::Replace,
            Self::Withdraw { .. } => Kind::Withdraw,
            Self::Reinstate { .. } => Kind::Reinstate,
            Self::Revise { .. } => Kind::Revise,
            Self::Rebase { .. } => Kind::Rebase,
            Self::Contract(_) => Kind::Contract,
            Self::Checkpoint { .. } => Kind::Checkpoint,
            Self::Verified(_) => Kind::Verified,
        }
    }
    /// The same with other values, or None if one of them has no counterpart.
    pub(super) fn with<U>(self, mut other: impl FnMut(T) -> Option<U>) -> Option<Fact<U>> {
        Some(match self {
            Self::Begin(begin) => Fact::Begin(begin),
            Self::Observe { tick, values } => {
                let values = values.into_iter().map(|(id, v)| Some((id, other(v)?)));
                let values = values.collect::<Option<_>>()?;
                Fact::Observe { tick, values }
            }
            Self::ObserveLate { tick, node, value } => Fact::ObserveLate {
                tick,
                node,
                value: other(value)?,
            },
            Self::Replace { tick, node, value } => Fact::Replace {
                tick,
                node,
                value: match value {
                    Some(value) => Some(other(value)?),
                    None => None,
                },
            },
            Self::Withdraw { tick, node } => Fact::Withdraw { tick, node },
            Self::Reinstate { tick, node } => Fact::Reinstate { tick, node },
            Self::Revise { from, reason } => Fact::Revise { from, reason },
            Self::Rebase { base } => Fact::Rebase { base },
            Self::Contract(contract) => Fact::Contract(contract),
            Self::Checkpoint { checkpoint, ticks } => Fact::Checkpoint { checkpoint, ticks },
            Self::Verified(receipt) => Fact::Verified(receipt),
        })
    }
}
impl<T: AsRef<[u8]>> Fact<T> {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Begin(begin) => {
                w.raw(&begin.lineage);
                w.byte(begin.subject as u8);
                w.blob(begin.name.as_bytes());
                w.blob(&begin.contract.encode());
            }
            Self::Observe { tick, values } => {
                w.u64(*tick);
                w.u64(values.len() as u64);
                for (id, value) in values {
                    w.u64(*id);
                    w.blob(value.as_ref());
                }
            }
            Self::ObserveLate { tick, node, value } => {
                w.u64(*tick);
                w.u64(*node);
                w.blob(value.as_ref());
            }
            Self::Replace { tick, node, value } => {
                w.u64(*tick);
                w.u64(*node);
                w.byte(value.is_some().into());
                value.iter().for_each(|value| w.blob(value.as_ref()));
            }
            Self::Withdraw { tick, node } | Self::Reinstate { tick, node } => {
                w.u64(*tick);
                w.u64(*node);
            }
            Self::Revise { from, reason } => {
                w.u64(*from);
                put_optional(w, reason.as_ref());
            }
            Self::Rebase { base } => w.raw(base),
            Self::Contract(contract) => w.blob(&contract.encode()),
            Self::Checkpoint { checkpoint, ticks } => {
                w.raw(checkpoint);
                w.u64(*ticks);
            }
            Self::Verified(receipt) => receipt.write(w),
        }
    }
}
impl<'a> Fact<&'a [u8]> {
    /// None if the content of this kind is not defined yet.
    fn read(kind: Kind, r: &mut Reader<'a>) -> Result<Option<Self>, Error> {
        Ok(Some(match kind {
            Kind::Begin => Self::Begin(Begin {
                lineage: r.pin()?,
                subject: match flag(r)? {
                    false => Subject::Session,
                    true => Subject::Evolution,
                },
                name: String::from_utf8(r.blob()?.into()).map_err(|_| Error::Invalid)?,
                contract: ExecutionContract::decode(r.blob()?)?,
            }),
            Kind::Observe => {
                let (tick, count) = (r.u64()?, r.u64()?);
                let mut values: Vec<(Id, &[u8])> = vec![];
                for _ in 0..count {
                    let id = r.u64()?;
                    if values.last().is_some_and(|(before, _)| *before >= id) {
                        return Err(Error::Invalid);
                    }
                    values.push((id, r.blob()?));
                }
                Self::Observe { tick, values }
            }
            Kind::ObserveLate => Self::ObserveLate {
                tick: r.u64()?,
                node: r.u64()?,
                value: r.blob()?,
            },
            Kind::Replace => Self::Replace {
                tick: r.u64()?,
                node: r.u64()?,
                value: flag(r)?.then(|| r.blob()).transpose()?,
            },
            Kind::Withdraw => Self::Withdraw {
                tick: r.u64()?,
                node: r.u64()?,
            },
            Kind::Reinstate => Self::Reinstate {
                tick: r.u64()?,
                node: r.u64()?,
            },
            Kind::Revise => Self::Revise {
                from: r.u64()?,
                reason: optional(r)?,
            },
            Kind::Rebase => Self::Rebase { base: r.pin()? },
            Kind::Contract => Self::Contract(ExecutionContract::decode(r.blob()?)?),
            Kind::Checkpoint => Self::Checkpoint {
                checkpoint: r.pin()?,
                ticks: r.u64()?,
            },
            Kind::Verified => Self::Verified(Receipt::read(r)?),
            Kind::Cut => return Ok(None),
        }))
    }
}
/// A pin, or a zero byte if there is none.
pub(super) fn put_optional(w: &mut Writer, pin: Option<&Pin>) {
    w.byte(pin.is_some().into());
    pin.into_iter().for_each(|pin| w.raw(pin));
}
pub(super) fn optional(r: &mut Reader<'_>) -> Result<Option<Pin>, Error> {
    flag(r)?.then(|| r.pin()).transpose()
}
/// Whether something follows.
pub(super) fn flag(r: &mut Reader<'_>) -> Result<bool, Error> {
    match r.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::Invalid),
    }
}
/// One entry, whole and with the right digest.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    number: u64,
    kind: Kind,
    commit: Pin,
    limit: Option<Work>,
    digest: Pin,
    bytes: Vec<u8>,
}
impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("number", &self.number)
            .field("kind", &self.kind)
            .field("commit", &Hex(&self.commit))
            .field("digest", &Hex(&self.digest))
            .finish_non_exhaustive()
    }
}
/// What stands before the content.
struct Head {
    number: u64,
    kind: u8,
    commit: Pin,
    limit: Option<Work>,
}
impl Head {
    fn write(&self, w: &mut Writer) {
        w.u64(self.number);
        w.byte(self.kind);
        w.raw(&self.commit);
        w.byte(self.limit.is_some().into());
        if let Some(limit) = &self.limit {
            let Work {
                operations,
                reads,
                cost,
                bytes,
                edits,
            } = *limit;
            let all = [operations, reads, cost, bytes, edits];
            all.into_iter().for_each(|most| w.u64(most));
        }
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        let (number, kind, commit) = (r.u64()?, r.byte()?, r.pin()?);
        let limit = match flag(r)? {
            true => Some(Work {
                operations: r.u64()?,
                reads: r.u64()?,
                cost: r.u64()?,
                bytes: r.u64()?,
                edits: r.u64()?,
            }),
            false => None,
        };
        // There is one way to say that nothing was bounded.
        if limit == Some(Work::UNLIMITED) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            number,
            kind,
            commit,
            limit,
        })
    }
}

/// The digest of an entry behind the one with this digest.
pub(super) fn digest(before: &Pin, bytes: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    h.chain_update(before).chain_update(bytes).finalize().into()
}
impl Entry {
    /// The entry behind this one, or the first.
    pub(super) fn seal<T: AsRef<[u8]>>(
        before: Option<&Self>,
        commit: Pin,
        limit: Option<Work>,
        fact: &Fact<T>,
    ) -> Self {
        let number = before.map_or(0, |before| before.number + 1);
        let kind = fact.kind();
        let mut w = Writer::new();
        let head = Head {
            number,
            kind: kind as u8,
            commit,
            limit,
        };
        head.write(&mut w);
        fact.write(&mut w);
        let bytes = w.finish();
        Self {
            number,
            kind,
            commit,
            limit,
            digest: digest(&before.map_or(START, |before| before.digest), &bytes),
            bytes,
        }
    }
    /// Check bytes that should stand behind this entry, or be the first.
    pub fn read(before: Option<&Self>, bytes: Vec<u8>, digest: Pin) -> Result<Self, Unread> {
        let number = before.map_or(0, |before| before.number + 1);
        Self::read_behind(&before.map_or(START, |b| b.digest), number, bytes, digest)
    }
    /// The same if only the digest of the one before is known.
    pub(super) fn read_behind(
        before: &Pin,
        number: u64,
        bytes: Vec<u8>,
        expected: Pin,
    ) -> Result<Self, Unread> {
        let damaged = |_| Unread::Damaged { entry: number };
        if digest(before, &bytes) != expected {
            return Err(damaged(Error::Invalid));
        }
        let head = Head::read(&mut Reader::new(&bytes)).map_err(damaged)?;
        let kind = head.kind;
        let known = Kind::of(kind).ok_or(Unread::Unknown {
            entry: number,
            kind,
        })?;
        if head.number != number || (known == Kind::Begin) != (number == 0) {
            return Err(damaged(Error::Invalid));
        }
        let entry = Self {
            number,
            kind: known,
            commit: head.commit,
            limit: head.limit,
            digest: expected,
            bytes,
        };
        entry.fact()?;
        Ok(entry)
    }
    /// Where a tick that this observed is read again.
    #[cfg(feature = "sqlite")]
    pub(super) fn filed(&self, tick: u64) -> (u64, Filed, usize) {
        let (number, digest) = (self.number, self.digest);
        (tick, Filed { number, digest }, self.bytes.len())
    }
    /// Its place in the log. The beginning is zero.
    pub fn number(&self) -> u64 {
        self.number
    }
    /// What it says, in one word.
    pub fn kind(&self) -> Kind {
        self.kind
    }
    /// The commit for the next tick after this call.
    pub fn commit(&self) -> Pin {
        self.commit
    }
    /// The logical work that the call was allowed, or None if that was not
    /// bounded. It is kept for whoever computes the call again. Making a session
    /// from its log does not hold anything to it yet.
    pub fn limit(&self) -> Option<Work> {
        self.limit
    }
    /// Covers this entry and every one before it.
    pub fn digest(&self) -> Pin {
        self.digest
    }
    /// All of it but the digest.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// Whether it names this checkpoint. Only an entry of that kind is decoded.
    pub(super) fn names(&self, digest: &Pin) -> bool {
        self.kind == Kind::Checkpoint
            && matches!(self.fact(), Ok(Fact::Checkpoint { checkpoint, .. }) if checkpoint == *digest)
    }
    /// Whether it says that a checkpoint was wrong.
    #[cfg(feature = "sqlite")]
    pub(super) fn is_refuting(&self) -> Result<bool, Unread> {
        Ok(matches!(self.fact()?, Fact::Verified(receipt) if receipt.finding.is_some()))
    }
    /// What it says, with values as the codec wrote them.
    pub fn fact(&self) -> Result<Fact<&[u8]>, Unread> {
        #[cfg(test)]
        DECODED.with(|decoded| decoded.set(decoded.get() + 1));
        let entry = self.number;
        let damaged = |_| Unread::Damaged { entry };
        let kind = self.kind;
        let mut r = Reader::new(&self.bytes);
        Head::read(&mut r).map_err(damaged)?;
        let fact = Fact::read(kind, &mut r).map_err(|error| match error {
            // A contract of a later format.
            Error::Unsupported => Unread::Unsupported { entry, kind },
            error => damaged(error),
        })?;
        let fact = fact.ok_or(Unread::Unsupported { entry, kind })?;
        r.finish().map_err(damaged)?;
        Ok(fact)
    }
}
/// Why a log cannot be read. Nothing behind the entry that it names was used.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unread {
    /// The entry is missing, or is not what its digest says.
    Damaged {
        /// Its number.
        entry: u64,
    },
    /// A kind that this version has never heard of.
    Unknown {
        /// The number of the entry.
        entry: u64,
        /// The number of the kind.
        kind: u8,
    },
    /// A kind that has a number and that this version cannot follow.
    Unsupported {
        /// The number of the entry.
        entry: u64,
        /// The kind.
        kind: Kind,
    },
}
impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged { entry } => write!(f, "entry {entry} of the log is missing or damaged"),
            Self::Unknown { entry, kind } => {
                write!(f, "entry {entry} of the log is of the unknown kind {kind}")
            }
            Self::Unsupported { entry, kind } => {
                write!(
                    f,
                    "entry {entry} of the log is a {kind:?}, which this version cannot follow"
                )
            }
        }
    }
}
impl error::Error for Unread {}
