//! Canonical declarations with typed, sorted properties.
use super::wire::{Reader, Writer};
use crate::{Error, Id, Pin};

/// Larger payloads belong in an external resource named by its digest.
const MAX_BODY: usize = 64 << 10;
/// Names carry a one-byte length.
const MAX_NAME: usize = u8::MAX as usize;

/// A typed property. Equality compares numbers. Storage preserves float bits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    /// A truth value.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// Unsigned 64-bit integer.
    Uint(u64),
    /// Finite binary64. Signed zero survives.
    Float(f64),
    /// UTF-8 text.
    Text(&'a str),
    /// Opaque bytes.
    Bytes(&'a [u8]),
    /// Digest and length of a payload held elsewhere. The graph names the
    /// resource. The consumer must obtain and admit it.
    Resource(Pin, u64),
}
/// Stored discriminants of [`Value`].
mod tag {
    pub const BOOL: u8 = 0;
    pub const INT: u8 = 1;
    pub const UINT: u8 = 2;
    pub const FLOAT: u8 = 3;
    pub const TEXT: u8 = 4;
    pub const BYTES: u8 = 5;
    pub const RESOURCE: u8 = 6;
}
impl<'a> Value<'a> {
    fn encode(&self, w: &mut Writer) -> Result<(), Error> {
        match *self {
            Value::Bool(v) => {
                w.byte(tag::BOOL);
                w.byte(v.into());
            }
            Value::Int(v) => {
                w.byte(tag::INT);
                w.u64(v as u64);
            }
            Value::Uint(v) => {
                w.byte(tag::UINT);
                w.u64(v);
            }
            Value::Float(v) => {
                w.byte(tag::FLOAT);
                w.u64(finite(v)?.to_bits());
            }
            Value::Text(v) => {
                w.byte(tag::TEXT);
                w.blob(v.as_bytes());
            }
            Value::Bytes(v) => {
                w.byte(tag::BYTES);
                w.blob(v);
            }
            Value::Resource(pin, len) => {
                w.byte(tag::RESOURCE);
                w.raw(&pin);
                w.u64(len);
            }
        }
        Ok(())
    }
    fn decode(r: &mut Reader<'a>) -> Result<Self, Error> {
        Ok(match r.byte()? {
            tag::BOOL => match r.byte()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Error::Invalid),
            },
            tag::INT => Value::Int(r.u64()? as i64),
            tag::UINT => Value::Uint(r.u64()?),
            tag::FLOAT => Value::Float(finite(f64::from_bits(r.u64()?))?),
            tag::TEXT => Value::Text(utf8(r.blob()?)?),
            tag::BYTES => Value::Bytes(r.blob()?),
            tag::RESOURCE => Value::Resource(r.pin()?, r.u64()?),
            _ => return Err(Error::Unsupported),
        })
    }
}
pub(crate) fn finite(v: f64) -> Result<f64, Error> {
    v.is_finite().then_some(v).ok_or(Error::Invalid)
}
fn utf8(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|_| Error::Invalid)
}
/// Labels, roles and property names share one ASCII identifier syntax.
fn identifier(s: &str) -> Result<&str, Error> {
    let start = |b: u8| b == b'_' || b.is_ascii_alphabetic();
    let mut bytes = s.bytes();
    let valid = s.len() <= MAX_NAME
        && bytes.next().is_some_and(start)
        && bytes.all(|b| start(b) || b.is_ascii_digit());
    valid.then_some(s).ok_or(Error::Invalid)
}
fn write_name(w: &mut Writer, name: &str) -> Result<(), Error> {
    let name = identifier(name)?;
    w.byte(name.len() as u8);
    w.raw(name.as_bytes());
    Ok(())
}
fn read_name<'a>(r: &mut Reader<'a>) -> Result<&'a str, Error> {
    let len = r.byte()?.into();
    identifier(utf8(r.raw(len)?)?)
}

/// Owned canonical declaration body. Property order does not affect the bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body(Vec<u8>);
impl Body {
    /// Declare a label or role, its source record and unique properties.
    ///
    /// The origin says which record of the application this came from. It is
    /// positive and otherwise free, so pass 1 if there is no such record.
    /// Names are ASCII letters, digits and underscores, and do not start with a
    /// digit.
    pub fn new(label: &str, origin: Id, properties: &[(&str, Value<'_>)]) -> Result<Self, Error> {
        let mut sorted: Vec<_> = properties.iter().collect();
        sorted.sort_by_key(|(name, _)| *name);
        if origin == 0 || sorted.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(Error::Invalid);
        }
        let mut w = Writer::new();
        w.u64(origin);
        write_name(&mut w, label)?;
        for (name, value) in sorted {
            write_name(&mut w, name)?;
            value.encode(&mut w)?;
            if w.len() > MAX_BODY {
                return Err(Error::Limit);
            }
        }
        Ok(Self(w.finish()))
    }
    /// Borrow the declared fields.
    pub fn record(&self) -> Record<'_> {
        Record::decode(&self.0).expect("canonical by construction")
    }
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
impl From<Record<'_>> for Body {
    fn from(record: Record<'_>) -> Self {
        Self(record.bytes.to_vec())
    }
}
/// The result of having checked the bytes of a record, which then need not be
/// checked again.
#[cfg(feature = "compute")]
#[derive(Clone, Copy)]
pub(crate) struct Checked {
    origin: Id,
    label: u8,
}
#[cfg(feature = "compute")]
impl Checked {
    /// The record in a copy of the bytes that this was made from.
    pub fn record<'a>(&self, bytes: &'a [u8]) -> Record<'a> {
        // The origin and the length of the label come first.
        let start = size_of::<Id>() + 1;
        let (head, properties) = bytes.split_at(start + usize::from(self.label));
        Record {
            label: utf8(&head[start..]).expect("checked before"),
            origin: self.origin,
            bytes,
            properties,
        }
    }
}
/// A borrowed declaration. Two records are equal when their bytes are equal,
/// so signed zeros and property types are significant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record<'a> {
    /// Node label or edge role.
    pub label: &'a str,
    /// Source record identifier in the publisher's provenance domain.
    pub origin: Id,
    bytes: &'a [u8],
    properties: &'a [u8],
}
impl<'a> Record<'a> {
    pub(crate) fn decode(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BODY {
            return Err(Error::Limit);
        }
        let mut r = Reader::new(bytes);
        let origin = r.u64()?;
        if origin == 0 {
            return Err(Error::Invalid);
        }
        let label = read_name(&mut r)?;
        let properties = r.rest();
        // Validate once so that iteration is total.
        let mut last = None;
        while !r.is_empty() {
            let name = read_name(&mut r)?;
            Value::decode(&mut r)?;
            if last.is_some_and(|l| l >= name) {
                return Err(Error::Invalid);
            }
            last = Some(name);
        }
        Ok(Self {
            label,
            origin,
            bytes,
            properties,
        })
    }
    /// Canonical stored bytes, covering every field.
    #[cfg(feature = "compute")]
    pub(crate) fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    /// What a copy of its bytes needs to become this record again.
    #[cfg(feature = "compute")]
    pub(crate) fn checked(&self) -> Checked {
        Checked {
            origin: self.origin,
            label: self.label.len() as u8,
        }
    }
    /// Properties in ascending name order.
    pub fn properties(&self) -> impl Iterator<Item = (&'a str, Value<'a>)> + 'a {
        let mut r = Reader::new(self.properties);
        std::iter::from_fn(move || {
            let name = read_name(&mut r).ok()?;
            Some((name, Value::decode(&mut r).ok()?))
        })
    }
    /// One property by name.
    pub fn get(&self, name: &str) -> Option<Value<'a>> {
        self.properties().find(|p| p.0 == name).map(|p| p.1)
    }
}
