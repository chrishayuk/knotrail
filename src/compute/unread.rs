//! What an operation saw, if it did not look at all of its inputs.
use super::{
    cause::{Method, Source},
    step::Ready,
    Input,
};
use crate::snapshot::{Error, Pin};
use std::mem::{size_of, size_of_val};

/// Slots of inputs, one bit for each.
#[derive(Debug, Default)]
pub(super) struct Slots(Box<[u64]>);
impl Slots {
    /// The inputs for which something is true.
    pub fn of<V>(inputs: &[Input<'_, V>], is_in: impl Fn(&Input<'_, V>) -> bool) -> Self {
        let words = inputs.chunks(u64::BITS as usize).map(|inputs| {
            let bits = (0..).zip(inputs);
            bits.fold(0, |word, (bit, input)| {
                word | u64::from(is_in(input)) << bit
            })
        });
        Self(words.collect())
    }
    pub fn contains(&self, slot: usize) -> bool {
        let word = self.0.get(slot / u64::BITS as usize);
        word.is_some_and(|word| word >> (slot % u64::BITS as usize) & 1 == 1)
    }
    fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }
}
/// Identifies everything that a run saw, and names the inputs that it left out.
///
/// An operation is a function of what it looks at. If all of that is the same
/// again, so is the result, whatever became of the other inputs.
#[derive(Debug)]
pub(super) struct Seen {
    digest: Pin,
    /// Never empty.
    unread: Slots,
}
fn digest<V>(method: &Method, ready: &Ready<'_, V>, unread: &Slots) -> Result<Pin, Error> {
    let source = |(slot, input): (usize, &Input<'_, V>)| match unread.contains(slot) {
        true => Some(Source::Unread),
        false => input.source(),
    };
    let sources = ready.inputs.iter().enumerate().map(source);
    let sources = sources.collect::<Option<Vec<_>>>().ok_or(Error::Invalid)?;
    ready.digest(method, sources)
}
impl Seen {
    /// None if the operation looked at every input.
    pub fn by<V>(method: &Method, ready: &Ready<'_, V>) -> Result<Option<Self>, Error> {
        let unread = Slots::of(&ready.inputs, |input| !input.is_read());
        if unread.is_empty() {
            return Ok(None);
        }
        let digest = digest(method, ready, &unread)?;
        Ok(Some(Self { digest, unread }))
    }
    /// Whether a run would see the same now.
    pub fn is_same<V>(&self, method: &Method, ready: &Ready<'_, V>) -> Result<bool, Error> {
        // With other uses a slot would mean something else, and their
        // declarations are part of the digest.
        Ok(digest(method, ready, &self.unread)? == self.digest)
    }
    pub fn is_unread(&self, slot: usize) -> bool {
        self.unread.contains(slot)
    }
    /// Bytes that this takes.
    pub fn size(&self) -> usize {
        size_of::<Self>() + size_of_val(&*self.unread.0)
    }
}
