//! What an operation saw, if it did not look at all of its inputs.
use super::{cause::Source, step::Ready, Input};
use crate::snapshot::{Error, Pin};

/// Identifies everything that a run saw, and names the inputs that it left out.
///
/// An operation is a function of what it looks at. If all of that is the same
/// again, so is the result, whatever became of the other inputs.
#[derive(Debug)]
pub(super) struct Seen {
    digest: Pin,
    /// Slots in ascending order, never empty.
    unread: Box<[usize]>,
}
fn digest<V>(version: &Pin, ready: &Ready<'_, V>, unread: &[usize]) -> Result<Pin, Error> {
    let source = |(slot, input): (usize, &Input<'_, V>)| match unread.binary_search(&slot) {
        Ok(_) => Some(Source::Unread),
        Err(_) => input.source(),
    };
    let sources = ready.inputs.iter().enumerate().map(source);
    let sources = sources.collect::<Option<Vec<_>>>().ok_or(Error::Invalid)?;
    ready.digest(version, sources)
}
impl Seen {
    /// None if the operation looked at every input.
    pub fn by<V>(version: &Pin, ready: &Ready<'_, V>) -> Result<Option<Self>, Error> {
        let inputs = ready.inputs.iter().enumerate();
        let left_out = inputs.filter(|(_, input)| !input.is_read());
        let unread: Box<[_]> = left_out.map(|(slot, _)| slot).collect();
        if unread.is_empty() {
            return Ok(None);
        }
        let digest = digest(version, ready, &unread)?;
        Ok(Some(Self { digest, unread }))
    }
    /// Whether a run would see the same now.
    pub fn is_same<V>(&self, version: &Pin, ready: &Ready<'_, V>) -> Result<bool, Error> {
        // With other uses a slot would mean something else, and their
        // declarations are part of the digest.
        Ok(digest(version, ready, &self.unread)? == self.digest)
    }
    pub fn is_unread(&self, slot: usize) -> bool {
        self.unread.binary_search(&slot).is_ok()
    }
}
