//! What a session's results rest on, besides the graph and the evidence.
use crate::{
    ordered2::wire::{Reader, Writer},
    Error, Pin,
};

/// The consumer's code as the log names it, in three parts, so that a refusal can
/// say which of them changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// See [`super::super::Operations::version`].
    pub operations: Pin,
    /// Names how values are written.
    pub codec: Pin,
    /// Names the numerical rules. None if the consumer declares none.
    pub numerics: Option<Pin>,
}
impl Contract {
    pub(super) fn write(&self, w: &mut Writer) {
        w.raw(&self.operations);
        w.raw(&self.codec);
        put_optional(w, self.numerics.as_ref());
    }
    pub(super) fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(Self {
            operations: r.pin()?,
            codec: r.pin()?,
            numerics: optional(r)?,
        })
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
