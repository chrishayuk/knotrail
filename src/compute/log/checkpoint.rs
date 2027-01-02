//! What a session was at one tick, as bytes that another process can go on from.
use super::entry::{flag, optional, put_optional};
use crate::{
    compute::{ExecutionContract, Place, Topic, Wait, CAUSE_VERSION},
    ordered2::wire::{Reader, Writer},
    Error, Hex, Pin,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt};

const DOMAIN: &[u8] = b"knotrail.checkpoint.4";

/// A result as a checkpoint holds it, with its value as the codec wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::compute) struct Stored {
    pub cause: Pin,
    pub provenance: Pin,
    pub held: StoredAs,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::compute) enum StoredAs {
    Value { identity: Pin, value: Vec<u8> },
    Pending(Vec<Wait>),
}
/// Everything in it but where it stands in a log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::compute) struct Content {
    pub contract: ExecutionContract,
    /// The [name of all methods](crate::compute::Methods::name) that the results were
    /// made under. Nobody goes on from it under another one.
    pub methods: Option<Pin>,
    /// Number of ticks.
    pub ticks: u64,
    /// The commit of each tick from the first of these on, and last that of the
    /// next tick. Each holds until the one after it.
    pub commits: Vec<(u64, Pin)>,
    /// All that a use with a delay can read from the next tick on.
    pub results: BTreeMap<Place, Stored>,
}
/// What a session was at one tick: the commits and the results that later ticks
/// can read. [`super::super::Session::checkpoint`] makes one.
///
/// It is not believed before somebody has [verified](super::Log::verify_session)
/// it. Keep its bytes and its digest beside the log.
#[derive(Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// The entry it stands on, and the digest of the log there.
    pub(super) on: (u64, Pin),
    /// Digest of the checkpoint before it, which has the commits before its own.
    pub(super) before: Option<Pin>,
    pub(super) content: Content,
    digest: Pin,
    bytes: Vec<u8>,
}
impl fmt::Debug for Checkpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checkpoint")
            .field("on", &self.on.0)
            .field("ticks", &self.content.ticks)
            .field("results", &self.content.results.len())
            .field("digest", &Hex(&self.digest))
            .finish_non_exhaustive()
    }
}
impl Checkpoint {
    pub(in crate::compute) fn new(on: (u64, Pin), before: Option<Pin>, content: Content) -> Self {
        let mut w = Writer::new();
        w.u64(on.0);
        w.raw(&on.1);
        put_optional(&mut w, before.as_ref());
        w.u64(CAUSE_VERSION);
        content.write(&mut w);
        let bytes = w.finish();
        Self {
            on,
            before,
            content,
            digest: digest(&bytes),
            bytes,
        }
    }
    /// Read what [`Checkpoint::as_bytes`] gave. Bytes that do not have this
    /// digest are refused as [`Error::Invalid`], and results under other rules
    /// for causes as [`Error::Unsupported`].
    pub fn read(bytes: Vec<u8>, expected: Pin) -> Result<Self, Error> {
        if digest(&bytes) != expected {
            return Err(Error::Invalid);
        }
        let mut r = Reader::new(&bytes);
        let (on, before) = ((r.u64()?, r.pin()?), optional(&mut r)?);
        if r.u64()? != CAUSE_VERSION {
            return Err(Error::Unsupported);
        }
        let content = Content::read(&mut r)?;
        r.finish()?;
        Ok(Self {
            on,
            before,
            content,
            digest: expected,
            bytes,
        })
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn content(&self) -> &Content {
        &self.content
    }
    /// The same without its results and its bytes, to know where a session can go on. Read
    /// it again before anything takes its results.
    #[cfg(feature = "sqlite")]
    pub(super) fn without_results(mut self) -> Self {
        self.content.results = BTreeMap::new();
        self.bytes = vec![];
        self
    }
    /// All of it but the digest.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// Covers all of it. The log names it.
    pub fn digest(&self) -> Pin {
        self.digest
    }
    /// Number of ticks before it.
    pub fn ticks(&self) -> u64 {
        self.content.ticks
    }
    /// Number of results in it.
    pub fn results(&self) -> usize {
        self.content.results.len()
    }
}
pub(super) fn digest(bytes: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    h.chain_update(bytes).finalize().into()
}
impl Content {
    fn write(&self, w: &mut Writer) {
        w.blob(&self.contract.encode());
        put_optional(w, self.methods.as_ref());
        w.u64(self.ticks);
        w.u64(self.commits.len() as u64);
        for (tick, pin) in &self.commits {
            w.u64(*tick);
            w.raw(pin);
        }
        w.u64(self.results.len() as u64);
        for ((tick, node), saved) in &self.results {
            w.u64(*tick);
            w.u64(*node);
            w.raw(&saved.cause);
            let apart = Some(&saved.provenance).filter(|pin| **pin != saved.cause);
            put_optional(w, apart);
            match &saved.held {
                StoredAs::Value { identity, value } => {
                    w.byte(1);
                    w.raw(identity);
                    w.blob(value);
                }
                StoredAs::Pending(waits) => {
                    w.byte(0);
                    w.u64(waits.len() as u64);
                    waits.iter().for_each(|wait| put_wait(w, wait));
                }
            }
        }
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        let contract = ExecutionContract::decode(r.blob()?)?;
        let methods = optional(r)?;
        let ticks = r.u64()?;
        let mut commits: Vec<(u64, Pin)> = vec![];
        for _ in 0..r.u64()? {
            let (tick, pin) = (r.u64()?, r.pin()?);
            let follows = |(before, same): &(u64, Pin)| *before < tick && *same != pin;
            if tick > ticks || !commits.last().is_none_or(follows) {
                return Err(Error::Invalid);
            }
            commits.push((tick, pin));
        }
        let mut results = BTreeMap::new();
        for _ in 0..r.u64()? {
            let place = (r.u64()?, r.u64()?);
            let last = results.last_key_value();
            if place.0 >= ticks || last.is_some_and(|(last, _)| *last >= place) {
                return Err(Error::Invalid);
            }
            let cause = r.pin()?;
            let provenance = optional(r)?.unwrap_or(cause);
            let held = match flag(r)? {
                true => StoredAs::Value {
                    identity: r.pin()?,
                    value: r.blob()?.into(),
                },
                false => {
                    let mut waits = vec![];
                    for _ in 0..r.u64()? {
                        waits.push(wait(r)?);
                    }
                    StoredAs::Pending(waits)
                }
            };
            let saved = Stored {
                cause,
                provenance,
                held,
            };
            results.insert(place, saved);
        }
        match commits.is_empty() {
            true => Err(Error::Invalid),
            false => Ok(Self {
                contract,
                methods,
                ticks,
                commits,
                results,
            }),
        }
    }
}
fn put_wait(w: &mut Writer, wait: &Wait) {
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
fn wait(r: &mut Reader<'_>) -> Result<Wait, Error> {
    Ok(match r.byte()? {
        0 => Wait::Observation,
        1 => Wait::Use(r.u64()?),
        2 => Wait::Declaration,
        3 => Wait::Topic(Topic::from_bytes(r.pin()?)),
        _ => return Err(Error::Invalid),
    })
}
/// The commit of a tick among such as a checkpoint lists.
pub(super) fn commit_at(commits: &[(u64, Pin)], tick: u64) -> Option<Pin> {
    let behind = commits.partition_point(|(from, _)| *from <= tick);
    Some(commits.get(behind.checked_sub(1)?)?.1)
}
/// Where a checkpoint differs from what the log says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Finding {
    /// This tick ran on another commit. The number of ticks stands for the next
    /// one.
    OtherCommit {
        /// The tick.
        tick: u64,
        /// The commit in the checkpoint.
        held: Pin,
        /// The commit that came out.
        made: Pin,
    },
    /// This result is missing, is another one or should not be there.
    Result {
        /// Its tick.
        tick: u64,
        /// Its occurrence.
        node: crate::Id,
    },
}
/// What came of verifying a checkpoint. It says nothing about any later state.
///
/// Whoever can write the file can write one of these. It guards against faults
/// and not against forgery.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Receipt {
    /// The entry that names the checkpoint. The digest of the checkpoint covers
    /// its contract and the digest of the log up to it.
    pub entry: u64,
    /// Digest of the checkpoint.
    pub checkpoint: Pin,
    /// The entry of the earlier checkpoint that this went out from, or zero for
    /// the beginning.
    pub from: u64,
    /// The first difference, or None if there is none.
    ///
    /// **Only whether there is one has an effect.** Every result is given up then, and an
    /// evolution learns again from its first tick. The place is for people. If the checkpoint
    /// that this went out from is wrong itself, a limit on
    /// [ticks that are held](crate::compute::Options::held_ticks) can name another place, and can
    /// find a difference where there is none without it. Then results from before that
    /// checkpoint are made again and not taken from there.
    pub finding: Option<Finding>,
    /// The [name of all methods](crate::compute::Methods::name) that it was computed
    /// again under, which is that of the checkpoint.
    pub methods: Option<Pin>,
    /// The program that verified it.
    pub by: String,
}
impl Receipt {
    /// Bytes for another process.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.write(&mut w);
        w.finish()
    }
    /// Read what [`Receipt::encode`] wrote.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let receipt = Self::read(&mut r)?;
        r.finish()?;
        Ok(receipt)
    }
    pub(super) fn write(&self, w: &mut Writer) {
        w.u64(self.entry);
        w.raw(&self.checkpoint);
        w.u64(self.from);
        match &self.finding {
            None => w.byte(0),
            Some(Finding::OtherCommit { tick, held, made }) => {
                w.byte(1);
                w.u64(*tick);
                w.raw(held);
                w.raw(made);
            }
            Some(Finding::Result { tick, node }) => {
                w.byte(2);
                w.u64(*tick);
                w.u64(*node);
            }
        }
        put_optional(w, self.methods.as_ref());
        w.blob(self.by.as_bytes());
    }
    pub(super) fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(Self {
            entry: r.u64()?,
            checkpoint: r.pin()?,
            from: r.u64()?,
            finding: match r.byte()? {
                0 => None,
                1 => Some(Finding::OtherCommit {
                    tick: r.u64()?,
                    held: r.pin()?,
                    made: r.pin()?,
                }),
                2 => Some(Finding::Result {
                    tick: r.u64()?,
                    node: r.u64()?,
                }),
                _ => return Err(Error::Invalid),
            },
            methods: optional(r)?,
            by: String::from_utf8(r.blob()?.into()).map_err(|_| Error::Invalid)?,
        })
    }
}
