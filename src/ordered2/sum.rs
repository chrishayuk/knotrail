//! Digests of rows added up.
use crate::Pin;

/// Four words of 64 bits that wrap around. The order does not matter, and equal
/// digests do not cancel out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sum(pub [u64; 4]);
impl Sum {
    fn each(&mut self, digest: &Pin, change: fn(u64, u64) -> u64) {
        for (sum, word) in self.0.iter_mut().zip(digest.as_chunks().0) {
            *sum = change(*sum, u64::from_le_bytes(*word));
        }
    }
    /// Its words behind each other.
    pub fn write(&self) -> Pin {
        let mut bytes = [0; 32];
        for (into, word) in bytes.as_chunks_mut().0.iter_mut().zip(self.0) {
            *into = word.to_le_bytes();
        }
        bytes
    }
    pub fn read(bytes: &Pin) -> Self {
        let mut sum = Self::default();
        sum.add(bytes);
        sum
    }
    pub fn add(&mut self, digest: &Pin) {
        self.each(digest, u64::wrapping_add);
    }
    pub fn take(&mut self, digest: &Pin) {
        self.each(digest, u64::wrapping_sub);
    }
}
