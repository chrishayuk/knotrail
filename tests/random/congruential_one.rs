//! Like `congruential`, but it adds one, so its numbers are others.
//! The same seed always gives the same numbers, and tests count on them.

pub struct Random(pub u64);
impl Random {
    /// The next number. Each test brings it into the range that it needs.
    pub fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0 >> 33
    }
}
