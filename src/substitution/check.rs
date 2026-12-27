//! What is kept of a recorded replacement that was looked at in a later commit.
use super::{stored, Receipt, Span, Verdict};
use crate::{
    ordered2::wire::{Reader, Writer},
    pin, Error, Pin,
};

/// Leads checks of v0.8, which name no span. Written only for one that was read
/// in this format.
const FIRST: &[u8] = b"knotrail.substitution.check.1";
/// Leads the bytes of a check.
const MAGIC: &[u8] = b"knotrail.substitution.check.2";

/// What a contract concluded about a recorded replacement as it stood in a
/// later commit. It says nothing about any other commit.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// The receipt it is about. See [`Receipt::identity`].
    pub receipt: Pin,
    /// The commit it was checked at, with the replacement.
    pub commit: Pin,
    /// The same commit with the replacement taken back. It is that of
    /// [`revert`](crate::ordered2::revert), and need not be published.
    pub without: Pin,
    /// See [`super::Contract::version`].
    pub contract: Pin,
    /// As in [`Receipt::span`].
    pub span: Option<Span>,
    /// Encoded evidence about the commit without the replacement.
    pub before: Vec<u8>,
    /// Encoded evidence about the commit as it is.
    pub after: Vec<u8>,
    /// What the contract concluded.
    pub verdict: Verdict,
}
impl Check {
    /// Bytes to store. [`Check::decode`] reads them.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut w = Writer::new();
        w.blob(match (&self.span, &self.verdict) {
            (Some(_), _) => MAGIC,
            (None, Verdict::Preferred { .. }) => return Err(Error::Invalid),
            (None, _) => FIRST,
        });
        w.raw(&self.receipt);
        w.raw(&self.commit);
        w.raw(&self.without);
        w.raw(&self.contract);
        self.span
            .iter()
            .for_each(|span| stored::write_span(&mut w, span));
        w.blob(&self.before);
        w.blob(&self.after);
        stored::write(&mut w, &self.verdict)?;
        Ok(stored::seal(w))
    }
    /// Read what [`Check::encode`] wrote. A digest at the end shows damage.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let format = r.blob()?;
        if ![FIRST, MAGIC].contains(&format) {
            return Err(Error::Unsupported);
        }
        let check = Self {
            receipt: r.pin()?,
            commit: r.pin()?,
            without: r.pin()?,
            contract: r.pin()?,
            span: match format == MAGIC {
                true => Some(stored::read_span(&mut r)?),
                false => None,
            },
            before: r.blob()?.to_vec(),
            after: r.blob()?.to_vec(),
            verdict: stored::read(&mut r)?,
        };
        if format == FIRST && matches!(check.verdict, Verdict::Preferred { .. }) {
            return Err(Error::Invalid);
        }
        stored::unseal(bytes, r)?;
        Ok(check)
    }
}
impl Receipt {
    /// The digest of [its bytes](Receipt::encode), by which a [`Check`] names it.
    pub fn identity(&self) -> Result<Pin, Error> {
        Ok(pin(&self.encode()?))
    }
}
