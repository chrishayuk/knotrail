//! What saving writes, and how much of it is allowed.
use crate::snapshot::Error;

/// What one save added to the file, without what the database needs to keep it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Written {
    /// Ticks of observations.
    pub ticks: u64,
    /// Results that were not there yet.
    pub results: u64,
    /// Encoded bytes of both, and of the entry that ties them together. It
    /// contains all replacements and withdrawals.
    pub bytes: u64,
}
/// Counts what a save is about to write.
pub(super) struct Quota {
    pub written: Written,
    most: u64,
}
impl Quota {
    pub fn new(most: u64) -> Self {
        Self {
            written: Written::default(),
            most,
        }
    }
    /// Take room for some bytes before they are written.
    fn take(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let bytes = self.written.bytes.saturating_add(bytes.len() as u64);
        if bytes > self.most {
            return Err(Error::Limit);
        }
        self.written.bytes = bytes;
        Ok(())
    }
    pub fn tick(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.take(bytes)?;
        self.written.ticks += 1;
        Ok(())
    }
    pub fn result(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.take(bytes)?;
        self.written.results += 1;
        Ok(())
    }
    pub fn head(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.take(bytes)
    }
}
