//! Small numbers that look random and are the same each time.

/// A xorshift generator. The seed must not be zero.
#[derive(Clone, Debug)]
pub struct Dice(pub u64);
impl Dice {
    /// A number below this one, which must not be zero.
    pub fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }
}
