//! Identity of a result by how it came about.
//!
//! The same digest serves as cause and as provenance. They differ only in what
//! they take from an input whose reader depends on the value alone.
use super::{Operations, Topic};
use crate::{
    ordered2::{Occurrence, Outgoing},
    Pin,
};
use sha2::{Digest, Sha256};

/// Which rules causes and provenances are built by. Another version gives every
/// result another cause, so results saved under it are not found.
pub const CAUSE_VERSION: u64 = 2;
/// Leads every cause, so that one of other rules is never the same.
const LEAD: &[u8] = b"knotrail.cause.2";
// The two say the same.
const _: () = assert!(LEAD[LEAD.len() - 1] == b'0' + CAUSE_VERSION as u8);

/// Separates the kinds of field in a cause.
#[repr(u8)]
enum Field {
    Operation,
    Use,
    Caused,
    Identified,
    BeforeStart,
    Observed,
    Override,
    Blocked,
    Pending,
    Watched,
    Found,
    Unread,
    Method,
    Version,
    Numerics,
}
/// What carries out an operation, by the consumer's names for it.
pub(super) struct Method {
    version: Pin,
    /// The numerical rules, if they are declared.
    numerics: Option<Pin>,
    /// If this operation has a name of its own.
    own: Option<Pin>,
}
impl Method {
    pub fn of<O: Operations>(ops: &O, node: &Occurrence<'_>) -> Self {
        Self {
            version: ops.version(),
            numerics: ops.numerics(),
            own: ops.methods().and_then(|methods| methods.of(node)),
        }
    }
}
/// Accumulates one cause. Fields are tagged and length-prefixed.
pub(super) struct Cause(Sha256);
impl Cause {
    fn field(&mut self, field: Field, bytes: &[u8]) {
        self.field_of(field, [bytes, &[]]);
    }
    /// One field whose bytes are these two, one after the other.
    fn field_of(&mut self, field: Field, [first, rest]: [&[u8]; 2]) {
        let mut start = [field as u8; 1 + size_of::<u64>()];
        start[1..].copy_from_slice(&((first.len() + rest.len()) as u64).to_le_bytes());
        self.0.update(start);
        self.0.update(first);
        if !rest.is_empty() {
            self.0.update(rest);
        }
    }
    /// The occurrence is included, so equal siblings keep separate results.
    pub fn operation(method: &Method, node: &Occurrence<'_>) -> Self {
        let mut cause = Self(Sha256::new());
        cause.field(Field::Version, LEAD);
        cause.field(Field::Operation, &method.version);
        if let Some(numerics) = &method.numerics {
            cause.field(Field::Numerics, numerics);
        }
        cause.field(Field::Operation, &node.id.to_le_bytes());
        cause.field(Field::Operation, node.record.as_bytes());
        if let Some(own) = &method.own {
            cause.field(Field::Method, own);
        }
        cause
    }
    /// A result supplied in place of running the operation.
    pub fn replaced(mut self, identity: &Pin) -> Pin {
        self.field(Field::Override, identity);
        self.finish()
    }
    pub fn input(&mut self, edge: &Outgoing<'_>, source: &Source) {
        // Its stored bytes, without putting them together: this runs for each
        // input of each operation.
        self.field_of(Field::Use, [&edge.head(), edge.record.as_bytes()]);
        match source {
            Source::Provenance(pin) => self.field(Field::Caused, pin),
            Source::Identity(pin) => self.field(Field::Identified, pin),
            Source::BeforeStart => self.field(Field::BeforeStart, &[]),
            Source::Blocked => self.field(Field::Blocked, &[]),
            Source::Pending => self.field(Field::Pending, &[]),
            Source::Unread => self.field(Field::Unread, &[]),
        }
    }
    /// Everything found under a topic, which may be nothing.
    pub fn found(&mut self, topic: &Topic, nodes: &[Occurrence<'_>]) {
        self.field(Field::Watched, topic.as_bytes());
        for node in nodes {
            self.field(Field::Found, &node.id.to_le_bytes());
            self.field(Field::Found, node.record.as_bytes());
        }
    }
    pub fn observed(&mut self, identity: &Pin) {
        self.field(Field::Observed, identity);
    }
    pub fn finish(self) -> Pin {
        self.0.finalize().into()
    }
}
/// What an input contributes to the cause of its reader.
#[derive(Clone, Copy)]
pub(super) enum Source {
    /// All of its history.
    Provenance(Pin),
    /// The reader depends on the value alone.
    Identity(Pin),
    BeforeStart,
    /// A candidate that the operation did not select.
    Blocked,
    /// It waits, and the reader does not depend on why.
    Pending,
    /// The operation did not look. Never part of a cause, only of what
    /// [`super::unread::Seen`] compares.
    Unread,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{Body, EdgeDecl, Value};

    #[test]
    fn a_use_counts_with_the_bytes_that_are_stored() {
        let used = EdgeDecl {
            id: 7,
            target: 2,
            port: 3,
            weight: -0.5,
            body: Body::new("role", 1, &[("key", Value::Uint(4))]).unwrap(),
        };
        let stored = used.encode().unwrap();
        let read = Outgoing::decode(Default::default(), &stored).unwrap();
        let (mut parts, mut whole) = (Cause(Sha256::new()), Cause(Sha256::new()));
        parts.input(&read, &Source::Pending);
        whole.field(Field::Use, &stored);
        whole.field(Field::Pending, &[]);
        assert_eq!(parts.finish(), whole.finish());
    }
}
