//! The table of places of a pack, in its directory. See `docs/dense-format.md#places`.
//!
//! Sections of [`SECTION`] values, each its first value and the distances from it in bits of
//! one width, so that any place is found without reading others.
use super::column::Places;
use crate::Error;

/// Places in a section, the last one with the rest.
pub(super) const SECTION: usize = 128;
/// Bytes that describe a section: its first value, where its bits begin and their width.
pub(super) const HEAD: usize = 17;
const WORD: usize = u64::BITS as usize;
const BYTE: usize = u8::BITS as usize;

fn width(value: u64) -> usize {
    (u64::BITS - value.leading_zeros()) as usize
}
fn bytes_of(len: usize, width: usize) -> Option<usize> {
    Some(len.checked_mul(width)?.div_ceil(BYTE))
}
/// The bytes of a table of these values. Any order can be written, and an ascending one
/// gives the narrowest widths.
pub(super) fn write(values: &[u64]) -> Vec<u8> {
    let (mut heads, mut bits) = (vec![], vec![]);
    for section in values.chunks(SECTION) {
        let first = *section.iter().min().expect("a section has a value");
        let most = section.iter().map(|v| v - first).max().unwrap_or(0);
        let w = width(most);
        heads.extend(first.to_le_bytes());
        heads.extend((bits.len() as u64).to_le_bytes());
        heads.push(w as u8);
        let (mut held, mut have) = (0u128, 0);
        for value in section {
            held |= u128::from(value - first) << have;
            have += w;
            while have >= BYTE {
                bits.push(held as u8);
                held >>= BYTE;
                have -= BYTE;
            }
        }
        if have > 0 {
            bits.push(held as u8);
        }
    }
    heads.extend(bits);
    heads
}
/// A table read from a directory, with every section found where it has to be.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct Table {
    /// Base, where its bits begin among `bits`, and their width.
    sections: Vec<(u64, usize, usize)>,
    bits: Vec<u8>,
    count: usize,
}
impl Table {
    pub fn read(mut bytes: Vec<u8>, count: usize) -> Result<Self, Error> {
        let sections = count.div_ceil(SECTION);
        let heads = sections.checked_mul(HEAD).ok_or(Error::Invalid)?;
        if count == 0 || heads > bytes.len() {
            return Err(Error::Invalid);
        }
        let mut all = Vec::with_capacity(sections);
        let mut next = 0usize;
        for (i, head) in bytes[..heads].as_chunks::<HEAD>().0.iter().enumerate() {
            let word =
                |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().expect("8 bytes"));
            let (first, at, w) = (word(0), word(8), usize::from(head[16]));
            let len = SECTION.min(count - i * SECTION);
            if w > WORD || at != next as u64 {
                return Err(Error::Invalid);
            }
            next = next
                .checked_add(bytes_of(len, w).ok_or(Error::Invalid)?)
                .ok_or(Error::Invalid)?;
            all.push((first, at as usize, w));
        }
        if heads.checked_add(next) != Some(bytes.len()) {
            return Err(Error::Invalid);
        }
        bytes.drain(..heads);
        let table = Self {
            sections: all,
            bits: bytes,
            count,
        };
        // A value beyond 64 bits is refused here, and not when it is first asked for.
        match (0..count as u64).all(|place| table.value(place).is_some()) {
            true => Ok(table),
            false => Err(Error::Invalid),
        }
    }
}
impl Places for Table {
    fn value(&self, place: u64) -> Option<u64> {
        let place = usize::try_from(place).ok().filter(|p| *p < self.count)?;
        let &(first, at, w) = self.sections.get(place / SECTION)?;
        let bit = (place % SECTION) * w;
        let mut word = [0u8; 16];
        let from = at + bit / BYTE;
        let tail = self.bits.get(from..)?;
        let len = tail.len().min(9);
        word[..len].copy_from_slice(&tail[..len]);
        let mask = match w {
            0 => 0,
            _ => u64::MAX >> (WORD - w),
        };
        let distance = (u128::from_le_bytes(word) >> (bit % BYTE)) as u64 & mask;
        first.checked_add(distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_comes_back_and_nothing_else() {
        let mut seed = 7u64;
        for count in [1, 2, 127, 128, 129, 300, 1000] {
            let mut values: Vec<u64> = (0..count)
                .map(|_| {
                    seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
                    seed
                })
                .collect();
            values.sort_unstable();
            values.push(u64::MAX);
            let bytes = write(&values);
            let table = Table::read(bytes.clone(), values.len()).unwrap();
            for (i, v) in values.iter().enumerate() {
                assert_eq!(table.value(i as u64), Some(*v));
            }
            assert_eq!(table.value(values.len() as u64), None);
            assert_eq!(table.value(u64::MAX), None);
            // Bytes for other places, fewer or more bytes, are refused.
            assert!(Table::read(bytes.clone(), values.len() + SECTION).is_err());
            assert!(Table::read(bytes[..bytes.len() - 1].to_vec(), values.len()).is_err());
            let mut longer = bytes.clone();
            longer.push(0);
            assert!(Table::read(longer, values.len()).is_err());
        }
        assert!(Table::read(vec![], 0).is_err());
    }
    #[test]
    fn a_sum_beyond_64_bits_is_refused_when_the_table_is_read() {
        // A section that begins at the top with distances of none and one.
        let section = |distances: u8| {
            let mut bytes = u64::MAX.to_le_bytes().to_vec();
            bytes.extend(0u64.to_le_bytes());
            bytes.extend([1, distances]);
            bytes
        };
        assert_eq!(Table::read(section(0b10), 2), Err(Error::Invalid));
        // The same width without a sum that is too large.
        let table = Table::read(section(0b00), 2).unwrap();
        assert_eq!(table.value(1), Some(u64::MAX));
    }
    #[test]
    fn a_section_whose_bits_begin_elsewhere_is_refused() {
        let values: Vec<u64> = (0..2 * SECTION as u64).map(|v| v * 3).collect();
        let bytes = write(&values);
        assert!(Table::read(bytes.clone(), values.len()).is_ok());
        // Where the bits of the second section begin, one byte later and one earlier. The
        // length of the whole is still right.
        let at = HEAD + 8;
        let begins = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        for moved in [begins + 1, begins - 1] {
            let mut harmed = bytes.clone();
            harmed[at..at + 8].copy_from_slice(&moved.to_le_bytes());
            assert_eq!(Table::read(harmed, values.len()), Err(Error::Invalid));
        }
    }
    #[test]
    fn values_in_any_order_come_back() {
        let values = [9, 3, u64::MAX, 0, 3];
        let table = Table::read(write(&values), values.len()).unwrap();
        for (i, v) in values.iter().enumerate() {
            assert_eq!(table.value(i as u64), Some(*v));
        }
    }
}
