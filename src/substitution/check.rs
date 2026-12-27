//! What is kept of a recorded replacement that was looked at in a later commit.
use super::{stored, Receipt, Verdict};
use crate::{
    ordered2::wire::{Reader, Writer},
    pin, Error, Pin,
};

/// Leads the bytes of a check.
const MAGIC: &[u8] = b"knotrail.substitution.check.1";
/// Leads checks that found a preference, so that a version that knows none
/// refuses them.
const PREFERRED: &[u8] = b"knotrail.substitution.check.2";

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
        w.blob(magic(&self.verdict));
        w.raw(&self.receipt);
        w.raw(&self.commit);
        w.raw(&self.without);
        w.raw(&self.contract);
        w.blob(&self.before);
        w.blob(&self.after);
        stored::write(&mut w, &self.verdict)?;
        Ok(stored::seal(w))
    }
    /// Read what [`Check::encode`] wrote. A digest at the end shows damage.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let format = r.blob()?;
        if ![MAGIC, PREFERRED].contains(&format) {
            return Err(Error::Unsupported);
        }
        let check = Self {
            receipt: r.pin()?,
            commit: r.pin()?,
            without: r.pin()?,
            contract: r.pin()?,
            before: r.blob()?.to_vec(),
            after: r.blob()?.to_vec(),
            verdict: stored::read(&mut r)?,
        };
        if magic(&check.verdict) != format {
            return Err(Error::Invalid);
        }
        stored::unseal(bytes, r)?;
        Ok(check)
    }
}
fn magic(verdict: &Verdict) -> &'static [u8] {
    match verdict {
        Verdict::Preferred { .. } => PREFERRED,
        _ => MAGIC,
    }
}
impl Receipt {
    /// The digest of [its bytes](Receipt::encode), by which a [`Check`] names it.
    pub fn identity(&self) -> Result<Pin, Error> {
        Ok(pin(&self.encode()?))
    }
}
