//! Byte-level encoding shared by every stored object. Little endian.
use crate::{Error, Pin};

/// Leads every hashed object, so no object can be mistaken for other data.
const MAGIC: &[u8; 4] = b"KTR2";
const DETAIL: usize = 3;
pub(crate) const PIN: usize = 32;
pub(crate) const WORD: usize = 8;

/// What a stored object is. Part of its hashed bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Kind {
    Chunk = b'T',
    State = b'S',
    Commit = b'C',
    Edits = b'X',
    Import = b'I',
    /// The root of an index. No commit names one, so it is no part of any
    /// history, and whatever is below it can be made again.
    #[cfg(feature = "compute")]
    Index = b'D',
}

/// Append-only encoder.
pub(crate) struct Writer(Vec<u8>);
impl Writer {
    pub fn new() -> Self {
        Self(vec![])
    }
    pub fn object(kind: Kind) -> Self {
        Self::detailed(kind, [0; DETAIL])
    }
    pub fn detailed(kind: Kind, detail: [u8; DETAIL]) -> Self {
        let mut w = Self(MAGIC.to_vec());
        w.byte(kind as u8);
        w.raw(&detail);
        w
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn raw(&mut self, bytes: &[u8]) {
        self.0.extend(bytes);
    }
    pub fn byte(&mut self, value: u8) {
        self.0.push(value);
    }
    pub fn u32(&mut self, value: u32) {
        self.raw(&value.to_le_bytes());
    }
    pub fn u64(&mut self, value: u64) {
        self.raw(&value.to_le_bytes());
    }
    /// The low bytes of a number known to fit.
    pub fn uint(&mut self, value: u64, width: usize) {
        self.raw(&value.to_le_bytes()[..width]);
    }
    /// Length-prefixed bytes.
    pub fn blob(&mut self, bytes: &[u8]) {
        self.u64(bytes.len() as u64);
        self.raw(bytes);
    }
    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}

/// Bounds-checked decoder over borrowed bytes.
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }
    /// Open an object of one kind that carries no detail bytes.
    pub fn object(bytes: &'a [u8], kind: Kind) -> Result<Self, Error> {
        let (detail, reader) = Self::detailed(bytes, kind)?;
        (detail == [0; DETAIL])
            .then_some(reader)
            .ok_or(Error::Invalid)
    }
    pub fn detailed(bytes: &'a [u8], kind: Kind) -> Result<([u8; DETAIL], Self), Error> {
        let mut r = Self(bytes);
        if r.raw(MAGIC.len())? != MAGIC || r.byte()? != kind as u8 {
            return Err(Error::Invalid);
        }
        Ok((r.array()?, r))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn rest(&self) -> &'a [u8] {
        self.0
    }
    pub fn raw(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(Error::Invalid)?;
        self.0 = tail;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, tail) = self.0.split_first_chunk().ok_or(Error::Invalid)?;
        self.0 = tail;
        Ok(*head)
    }
    pub fn byte(&mut self) -> Result<u8, Error> {
        self.array().map(|[b]| b)
    }
    pub fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_le_bytes)
    }
    pub fn u64(&mut self) -> Result<u64, Error> {
        self.array().map(u64::from_le_bytes)
    }
    pub fn size(&mut self) -> Result<usize, Error> {
        self.u64()?.try_into().map_err(|_| Error::Limit)
    }
    pub fn pin(&mut self) -> Result<Pin, Error> {
        self.array()
    }
    pub fn blob(&mut self) -> Result<&'a [u8], Error> {
        let len = self.size()?;
        self.raw(len)
    }
    /// Require that everything was consumed.
    pub fn finish(self) -> Result<(), Error> {
        self.is_empty().then_some(()).ok_or(Error::Invalid)
    }
}
