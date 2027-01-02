//! What a consumer's results rest on, besides the graph and the evidence.
use super::{Codec, Operations};
use crate::{
    ordered2::wire::{Reader, Writer},
    Error, Pin,
};

/// Leads the bytes of a contract.
const MAGIC: &[u8] = b"knotrail.contract.1";

/// The consumer's code as saved state names it. Its parts stay apart, so that a
/// refusal can say which of them changed.
///
/// [`Operations::methods`] are not here, because another one of them is no reason to
/// refuse a session. A saved one names them beside this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionContract {
    /// See [`Operations::version`].
    pub operations: Pin,
    /// See [`Codec::version`].
    pub codec: Pin,
    /// See [`Operations::numerics`]. None if nothing is declared.
    pub numerics: Option<Pin>,
}
impl ExecutionContract {
    /// What these two declare now.
    pub fn of<O: Operations, C: Codec<Value = O::Value>>(ops: &O, codec: &C) -> Self {
        Self {
            operations: ops.version(),
            codec: codec.version(),
            numerics: ops.numerics(),
        }
    }
    /// The names of the parts in which the two differ.
    pub(super) fn parts_unlike(&self, other: &Self) -> impl Iterator<Item = &'static str> {
        let parts = [
            ("operations", self.operations != other.operations),
            ("codec", self.codec != other.codec),
            ("numerics", self.numerics != other.numerics),
        ];
        parts
            .into_iter()
            .filter_map(|(part, differs)| differs.then_some(part))
    }
    /// Bytes to store. Equal contracts have equal bytes, and others never do.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.blob(MAGIC);
        w.raw(&self.operations);
        w.raw(&self.codec);
        w.byte(self.numerics.is_some().into());
        self.numerics.iter().for_each(|pin| w.raw(pin));
        w.finish()
    }
    /// Read what [`ExecutionContract::encode`] wrote. Another format is
    /// refused as [`Error::Unsupported`].
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        if r.blob()? != MAGIC {
            return Err(Error::Unsupported);
        }
        let contract = Self {
            operations: r.pin()?,
            codec: r.pin()?,
            numerics: match r.byte()? {
                0 => None,
                1 => Some(r.pin()?),
                _ => return Err(Error::Invalid),
            },
        };
        r.finish()?;
        Ok(contract)
    }
}
