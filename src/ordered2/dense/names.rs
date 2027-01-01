//! The digests of a pack that is being written, in the order of their numbers.
use super::block::Numbers;
use crate::Pin;

/// So many digests are in one piece. Pieces are not moved when more come, so nothing is in
/// memory twice while this grows.
const PIECE: usize = 1 << 12;
/// No object has this number.
const FREE: u32 = u32::MAX;

/// Keeps every digest once, and 5 to 11 bytes more to find its number.
#[derive(Default)]
pub(super) struct Names {
    pieces: Vec<Vec<Pin>>,
    len: usize,
    /// Numbers, each at the first free place from where its digest says. Never full, and its
    /// length is a power of two.
    places: Vec<u32>,
}
impl Names {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn get(&self, number: usize) -> Option<Pin> {
        self.pieces
            .get(number / PIECE)?
            .get(number % PIECE)
            .copied()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Pin> {
        self.pieces.iter().flatten()
    }
    /// Give a digest the next number. False if it has one, or if there are no more.
    pub fn push(&mut self, id: Pin) -> bool {
        let Some(number) = u32::try_from(self.len).ok().filter(|n| *n != FREE) else {
            return false;
        };
        if (self.len + 1) * 4 > self.places.len() * 3 {
            self.grow();
        }
        let place = self.place(&id);
        if self.places[place] != FREE {
            return false;
        }
        self.places[place] = number;
        if self.len.is_multiple_of(PIECE) {
            self.pieces.push(Vec::with_capacity(PIECE));
        }
        self.pieces[self.len / PIECE].push(id);
        self.len += 1;
        true
    }
    /// All numbers in the order of their digests. The last thing that is asked for.
    pub fn ascending(mut self) -> Vec<u32> {
        // It is not needed any more, and the order takes its place.
        self.places = vec![];
        let mut order: Vec<u32> = (0..self.len as u32).collect();
        order.sort_unstable_by_key(|n| self.pieces[*n as usize / PIECE][*n as usize % PIECE]);
        order
    }
    fn grow(&mut self) {
        let wanted = (self.places.len() * 2).max(64);
        // The old one goes first. Everything in it can be found again.
        self.places = vec![];
        self.places = vec![FREE; wanted];
        for number in 0..self.len {
            let place = self.place(&self.pieces[number / PIECE][number % PIECE]);
            self.places[place] = number as u32;
        }
    }
    /// Where the number of this digest is, or would be.
    fn place(&self, id: &Pin) -> usize {
        let last = self.places.len() - 1;
        // Digests are uniform already.
        let word = id.first_chunk().map_or(0, |w| u64::from_le_bytes(*w));
        let mut at = word as usize & last;
        while self.places[at] != FREE && self.get(self.places[at] as usize).as_ref() != Some(id) {
            at = (at + 1) & last;
        }
        at
    }
}
impl Numbers for Names {
    fn number(&self, id: &Pin) -> Option<usize> {
        if self.places.is_empty() {
            return None;
        }
        let number = self.places[self.place(id)];
        (number != FREE).then_some(number as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin;

    #[test]
    fn every_digest_has_one_number() {
        let id = |n: usize| match n % 3 {
            // Many that begin alike, so that they want the same place.
            0 => {
                let mut id = [255; 32];
                id[8..16].copy_from_slice(&n.to_le_bytes());
                id
            }
            _ => pin(&n.to_le_bytes()),
        };
        let mut names = Names::default();
        assert_eq!((names.number(&id(0)), names.get(0)), (None, None));
        let many = PIECE + 100;
        for n in 0..many {
            assert_eq!(names.number(&id(n)), None);
            assert!(names.push(id(n)) && !names.push(id(n / 2)));
            assert_eq!(names.len(), n + 1);
        }
        for n in 0..many {
            assert_eq!(names.number(&id(n)), Some(n));
            assert_eq!(names.get(n), Some(id(n)));
        }
        assert_eq!(names.get(many), None);
        assert!(names.iter().copied().eq((0..many).map(id)));
        let mut expected: Vec<u32> = (0..many as u32).collect();
        expected.sort_by_key(|n| id(*n as usize));
        assert_eq!(names.ascending(), expected);
    }
}
