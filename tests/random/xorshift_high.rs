//! An xorshift generator that leaves out the low bits of its state.
//! The same seed always gives the same numbers, and tests count on them.

pub struct Random(pub u64);
impl Random {
    /// The next number. Each test brings it into the range that it needs.
    pub fn draw(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 20
    }
}
