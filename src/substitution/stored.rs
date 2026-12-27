//! What the stored forms of receipts and checks share.
use super::Verdict;
use crate::{
    ordered2::wire::{Reader, Writer},
    pin, Error,
};

/// Verdicts as they are stored.
mod code {
    pub const REJECTED: u8 = 0;
    pub const ACCEPTED: u8 = 1;
    /// The reason follows.
    pub const INSUFFICIENT: u8 = 2;
}
pub(super) fn write(w: &mut Writer, verdict: &Verdict) -> Result<(), Error> {
    match verdict {
        Verdict::Rejected => w.byte(code::REJECTED),
        Verdict::Accepted => w.byte(code::ACCEPTED),
        Verdict::Insufficient(missing) => {
            w.byte(code::INSUFFICIENT);
            w.blob(missing.as_bytes());
        }
    }
    Ok(())
}
pub(super) fn read(r: &mut Reader<'_>) -> Result<Verdict, Error> {
    Ok(match r.byte()? {
        code::REJECTED => Verdict::Rejected,
        code::ACCEPTED => Verdict::Accepted,
        code::INSUFFICIENT => Verdict::Insufficient(text(r)?),
        _ => return Err(Error::Invalid),
    })
}
fn text(r: &mut Reader<'_>) -> Result<String, Error> {
    String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Invalid)
}
/// The bytes with their digest at the end.
pub(super) fn seal(w: Writer) -> Vec<u8> {
    let mut bytes = w.finish();
    bytes.extend(pin(&bytes));
    bytes
}
/// What is left to read must be the digest of everything before it.
pub(super) fn unseal(bytes: &[u8], mut rest: Reader<'_>) -> Result<(), Error> {
    let content = &bytes[..bytes.len() - rest.rest().len()];
    if rest.pin()? != pin(content) {
        return Err(Error::Invalid);
    }
    rest.finish()
}
