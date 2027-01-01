//! Columns of whole numbers, each in the cheapest of a few plain forms.
//!
//! A reader trusts nothing here. Lengths come from the caller, who has limited them, and
//! never from a column.
use crate::Error;

/// Distinct values that a table can have.
const TABLE: usize = 16;
/// Tags from here on relate a column to another one.
const RELATED: u8 = 8;
/// A related value can be this many powers of two from the other, itself included.
const SHIFTS: u8 = 4;
const BYTE: usize = u8::BITS as usize;
const WORD: usize = u64::BITS as usize;

/// First byte of a column.
mod form {
    /// Distances from the smallest.
    pub const NEAR: u8 = 0;
    /// The first, then the distance of each from the one before.
    pub const STEPS: u8 = 1;
    /// Each with a length of its own.
    pub const EACH: u8 = 2;
    /// The distinct ones, then which of them.
    pub const TABLE: u8 = 3;
}

fn width(value: u64) -> usize {
    (u64::BITS - value.leading_zeros()) as usize
}
/// Small numbers for small distances in both directions.
fn fold(value: u64, from: u64) -> u64 {
    let distance = value.wrapping_sub(from) as i64;
    ((distance << 1) ^ (distance >> 63)) as u64
}
fn unfold(folded: u64, from: u64) -> u64 {
    from.wrapping_add((folded >> 1) ^ (folded & 1).wrapping_neg())
}
fn var_len(value: u64) -> usize {
    width(value).max(1).div_ceil(7)
}

/// Bytes of a block under construction.
#[derive(Default)]
pub(super) struct Out(pub Vec<u8>);
impl Out {
    pub fn byte(&mut self, value: u8) {
        self.0.push(value);
    }
    pub fn raw(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
    /// Seven bits in a byte, the lowest first.
    pub fn var(&mut self, mut value: u64) {
        while value > 127 {
            self.0.push(value as u8 | 128);
            value >>= 7;
        }
        self.0.push(value as u8);
    }
    fn bits(&mut self, values: impl Iterator<Item = u64>, width: usize) {
        let (mut held, mut have) = (0u128, 0);
        for value in values {
            held |= u128::from(value) << have;
            have += width;
            while have >= BYTE {
                self.0.push(held as u8);
                held >>= BYTE;
                have -= BYTE;
            }
        }
        if have > 0 {
            self.0.push(held as u8);
        }
    }
    fn near(&mut self, values: impl Iterator<Item = u64> + Clone) {
        let (least, most) = ends(values.clone());
        let width = width(most - least);
        self.var(least);
        self.byte(width as u8);
        self.bits(values.map(|v| v - least), width);
    }
    /// Write a column. The reader has to know its length, and give the same others.
    pub fn numbers(&mut self, values: &[u64], others: &[&[u64]]) {
        let Some(first) = values.first() else { return };
        let (len, all) = (values.len(), values.iter().copied());
        let steps = || values.windows(2).map(|w| fold(w[1], w[0]));
        let related = |other: usize, shift: u8| {
            let pairs = values.iter().zip(others[other]);
            pairs.map(move |(v, o)| fold(*v, o.wrapping_shl(shift.into())))
        };
        let mut best = (near_len(all.clone(), len), form::NEAR);
        // Nothing is shorter than a constant column.
        if best.0 > 3 {
            if len > 1 {
                let size = var_len(*first) + near_len(steps(), len - 1);
                best = best.min((size, form::STEPS));
            }
            best = best.min((all.clone().map(var_len).sum(), form::EACH));
            for other in 0..others.len() {
                for shift in 0..SHIFTS {
                    let tag = RELATED + SHIFTS * other as u8 + shift;
                    best = best.min((near_len(related(other, shift), len), tag));
                }
            }
        }
        let table = table(values);
        if let Some(table) = &table {
            let which = (len * width(table.len() as u64 - 1)).div_ceil(BYTE);
            let size = 1 + table.iter().map(|v| var_len(*v)).sum::<usize>() + which;
            best = best.min((size, form::TABLE));
        }
        self.byte(best.1);
        match (best.1, table) {
            (form::NEAR, _) => self.near(all),
            (form::STEPS, _) => {
                self.var(*first);
                self.near(steps());
            }
            (form::TABLE, Some(table)) => {
                self.byte(table.len() as u8);
                table.iter().for_each(|v| self.var(*v));
                let place = |v| table.iter().position(|t| *t == v).unwrap_or(0) as u64;
                self.bits(all.map(place), width(table.len() as u64 - 1));
            }
            (tag, _) if tag >= RELATED => {
                let tag = tag - RELATED;
                self.near(related((tag / SHIFTS).into(), tag % SHIFTS));
            }
            _ => all.for_each(|v| self.var(v)),
        }
    }
}
fn ends(values: impl Iterator<Item = u64>) -> (u64, u64) {
    let (least, most) = values.fold((u64::MAX, 0), |(a, b), v| (a.min(v), b.max(v)));
    (least.min(most), most)
}
fn near_len(values: impl Iterator<Item = u64>, len: usize) -> usize {
    let (least, most) = ends(values);
    var_len(least) + 1 + (len * width(most - least)).div_ceil(BYTE)
}
/// The distinct values in the order of their first use, if they are few.
fn table(values: &[u64]) -> Option<Vec<u64>> {
    let mut found = vec![];
    for value in values {
        if !found.contains(value) {
            if found.len() == TABLE {
                return None;
            }
            found.push(*value);
        }
    }
    Some(found)
}

/// Bounds-checked reader of what [`Out`] wrote.
#[derive(Clone, Copy)]
pub(super) struct In<'a>(&'a [u8]);
impl<'a> In<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }
    pub fn raw(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self.0.split_at_checked(len).ok_or(Error::Invalid)?;
        self.0 = rest;
        Ok(head)
    }
    pub fn byte(&mut self) -> Result<u8, Error> {
        let (first, rest) = self.0.split_first().ok_or(Error::Invalid)?;
        self.0 = rest;
        Ok(*first)
    }
    pub fn var(&mut self) -> Result<u64, Error> {
        let mut value = 0;
        for shift in (0..WORD).step_by(7) {
            let byte = self.byte()?;
            let part = u64::from(byte & 127);
            if (part << shift) >> shift != part {
                return Err(Error::Invalid);
            }
            value |= part << shift;
            if byte < 128 {
                return Ok(value);
            }
        }
        Err(Error::Invalid)
    }
    #[cfg(feature = "dense")]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// What was read since this one was copied.
    #[cfg(feature = "dense")]
    pub fn until(self, later: &Self) -> &'a [u8] {
        &self.0[..self.0.len() - later.0.len()]
    }
    /// A number that is at most this.
    pub fn limited(&mut self, most: usize) -> Result<usize, Error> {
        let value = usize::try_from(self.var()?).map_err(|_| Error::Invalid)?;
        (value <= most).then_some(value).ok_or(Error::Invalid)
    }
    pub fn finish(self) -> Result<(), Error> {
        self.0.is_empty().then_some(()).ok_or(Error::Invalid)
    }
    fn bits(&mut self, len: usize, width: usize, mut each: impl FnMut(u64)) -> Result<(), Error> {
        if width > WORD {
            return Err(Error::Invalid);
        }
        let size = len.checked_mul(width).ok_or(Error::Invalid)?.div_ceil(BYTE);
        let bytes = self.raw(size)?;
        let mask = match width {
            0 => 0,
            _ => u64::MAX >> (WORD - width),
        };
        for i in 0..len {
            let at = i * width;
            let tail = &bytes[at / BYTE..];
            // A number of up to 57 bits lies within eight bytes wherever it begins.
            let value = match tail.first_chunk() {
                Some(word) if width <= WORD - BYTE + 1 => u64::from_le_bytes(*word) >> (at % BYTE),
                _ => {
                    let mut word = [0; 16];
                    let len = tail.len().min(9);
                    word[..len].copy_from_slice(&tail[..len]);
                    (u128::from_le_bytes(word) >> (at % BYTE)) as u64
                }
            };
            each(value & mask);
        }
        Ok(())
    }
    fn near(&mut self, len: usize, mut each: impl FnMut(u64)) -> Result<(), Error> {
        let (least, width) = (self.var()?, self.byte()?);
        // Too large a sum gives a wrong number, which the digest of the object refuses.
        self.bits(len, width.into(), |v| each(least.wrapping_add(v)))
    }
    /// Read a column that was written with the same others. **The caller has limited the
    /// length,** since a constant column says nothing about it.
    pub fn numbers(&mut self, len: usize, others: &[&[u64]]) -> Result<Vec<u64>, Error> {
        let mut out = Vec::with_capacity(len);
        if len == 0 {
            return Ok(out);
        }
        match self.byte()? {
            form::NEAR => self.near(len, |v| out.push(v))?,
            form::STEPS => {
                let mut last = self.var()?;
                out.push(last);
                self.near(len - 1, |step| {
                    last = unfold(step, last);
                    out.push(last);
                })?;
            }
            form::EACH => {
                for _ in 0..len {
                    out.push(self.var()?);
                }
            }
            form::TABLE => {
                let count = usize::from(self.byte()?);
                if count == 0 || count > TABLE {
                    return Err(Error::Invalid);
                }
                let mut table = [0; TABLE];
                for value in &mut table[..count] {
                    *value = self.var()?;
                }
                let mut is_there = true;
                self.bits(len, width(count as u64 - 1), |i| {
                    is_there &= i < count as u64;
                    out.push(table.get(i as usize).copied().unwrap_or(0));
                })?;
                if !is_there {
                    return Err(Error::Invalid);
                }
            }
            tag => {
                let tag = tag.checked_sub(RELATED).ok_or(Error::Invalid)?;
                let other = others.get(usize::from(tag / SHIFTS));
                let other = other.filter(|o| o.len() == len).ok_or(Error::Invalid)?;
                let (mut from, shift) = (other.iter(), u32::from(tag % SHIFTS));
                self.near(len, |folded| {
                    let from = from.next().copied().unwrap_or(0);
                    out.push(unfold(folded, from.wrapping_shl(shift)));
                })?;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both_ways(values: &[u64], others: &[&[u64]]) -> usize {
        let mut out = Out::default();
        out.numbers(values, others);
        let mut read = In::new(&out.0);
        assert_eq!(read.numbers(values.len(), others).unwrap(), values);
        read.finish().unwrap();
        for cut in 0..out.0.len() {
            let mut read = In::new(&out.0[..cut]);
            assert!(read.numbers(values.len(), others).is_err());
        }
        out.0.len()
    }
    #[test]
    fn every_form_comes_back_and_the_cheap_one_is_taken() {
        let owners: Vec<u64> = (0..100).map(|i| (1 << 60) + i * i * 0x1234_5678).collect();
        let edges: Vec<u64> = owners.iter().map(|o| o.wrapping_shl(2) + 1).collect();
        assert!(both_ways(&edges, &[&owners]) < 6);
        assert!(both_ways(&[7; 200], &[]) < 5);
        assert!(both_ways(&(500..700).collect::<Vec<_>>(), &[]) < 8);
        assert!(both_ways(&owners, &[]) < 100 * 8);
        let far: Vec<u64> = (0..64).map(|i| [0, u64::MAX, 5][i % 3]).collect();
        assert!(both_ways(&far, &[]) < 40);
    }
    #[test]
    fn numbers_of_every_width_come_back() {
        for width in 0..=64u32 {
            let top = u64::MAX.checked_shr(64 - width).unwrap_or(0);
            let mut seed = 1u64;
            let values: Vec<u64> = (0..67)
                .map(|_| {
                    seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
                    seed & top
                })
                .chain([0, top])
                .collect();
            both_ways(&values, &[]);
            both_ways(&values, &[&values]);
        }
        assert_eq!(
            In::new(&[form::NEAR, 0, 65]).numbers(1, &[]),
            Err(Error::Invalid)
        );
        assert_eq!(
            In::new(&[RELATED, 0, 0]).numbers(1, &[]),
            Err(Error::Invalid)
        );
        assert_eq!(In::new(&[255; 11]).var(), Err(Error::Invalid));
    }
}
