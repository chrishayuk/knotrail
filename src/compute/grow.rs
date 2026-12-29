//! Lists with one element for each tick, for as long as a session lives.

/// The least that a list grows by.
const STEP: usize = 16;
/// A list grows by this part of its length. Doubling would leave up to half of it empty.
const PART: usize = 8;

/// Make room for this many elements in all. Every element is moved about as often as there are
/// parts, however long the list gets.
pub(super) fn make_room<T>(list: &mut Vec<T>, length: usize) {
    if list.capacity() < length {
        let more = length - list.len();
        list.reserve_exact(more.max(list.len() / PART).max(STEP));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_stays_empty_and_little_is_moved() {
        let (mut list, mut moved) = (vec![], 0);
        for n in 0..100_000usize {
            let before = list.capacity();
            make_room(&mut list, n + 1);
            moved += if list.capacity() == before { 0 } else { n };
            list.push(n);
            assert!(list.capacity() <= list.len() + list.len() / PART + STEP);
        }
        assert!(moved <= (PART + 2) * list.len(), "{moved}");
        make_room(&mut list, 150_000);
        assert!(list.capacity() >= 150_000);
    }
}
