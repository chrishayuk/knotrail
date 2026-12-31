//! Bounded partial matching. Callers own eligibility, probe meanings and revision identity.
use knotrail::postings::Postings;
use std::cmp::Reverse;

pub type Signal = [u8; 4];

pub struct Catalogue {
    width: usize,
    revision: u64,
    len: usize,
    lists: Postings<u64, Reverse<usize>>,
}
fn key(s: Signal, mask: usize) -> u64 {
    let mut result = mask as u64;
    for (i, v) in s.iter().enumerate() {
        if mask & (1 << i) != 0 {
            result |= (*v as u64) << (4 + 8 * i);
        }
    }
    result
}
impl Catalogue {
    pub fn new(width: usize, revision: u64) -> Self {
        assert!((1..=4).contains(&width));
        Self {
            width,
            revision,
            len: 0,
            lists: Postings::new(),
        }
    }
    pub fn push(&mut self, s: Signal) {
        for mask in 1..(1 << self.width) {
            assert!(self.lists.insert(key(s, mask), Reverse(self.len)));
        }
        self.len += 1;
    }
    pub fn select(
        &self,
        revision: u64,
        queries: &[Signal],
        limit: usize,
        visits: &mut usize,
    ) -> Vec<usize> {
        assert_eq!(revision, self.revision, "rebuild after revision");
        assert!(!queries.is_empty());
        let n = limit.min(self.len);
        let mut result = Vec::with_capacity(n);
        if n == 0 {
            return result;
        }
        // At score k every matching owner appears in a posting for a k-subset.
        // Older entries beyond n already have n at least equally good newer peers.
        let mut tier = Vec::new();
        for score in (1..=self.width).rev() {
            tier.clear();
            for mask in 1usize..(1 << self.width) {
                if mask.count_ones() as usize != score {
                    continue;
                }
                for &q in queries {
                    if let Some(bucket) = self.lists.bucket(&key(q, mask)) {
                        for Reverse(i) in bucket.owners().take(n) {
                            *visits += 1;
                            tier.push(i);
                        }
                    }
                }
            }
            tier.sort_unstable_by(|a, b| b.cmp(a));
            tier.dedup();
            for &i in &tier {
                if !result.contains(&i) {
                    result.push(i);
                }
                if result.len() == n {
                    return result;
                }
            }
        }
        for i in (0..self.len).rev().take(n) {
            if !result.contains(&i) {
                result.push(i);
            }
            if result.len() == n {
                break;
            }
        }
        result
    }
}
pub fn brute(signals: &[Signal], width: usize, queries: &[Signal], cap: usize) -> Vec<usize> {
    let mut hits: Vec<_> = signals
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let score = queries
                .iter()
                .map(|q| (0..width).filter(|&j| s[j] == q[j]).count())
                .max()
                .unwrap();
            Reverse((score, i))
        })
        .collect();
    hits.sort_unstable();
    hits.into_iter()
        .take(cap)
        .map(|Reverse((_, i))| i)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_matches_include_recency_and_respect_all_limits() {
        let rows: Vec<Signal> = (0..200).map(|i| [i % 13, i % 5, i % 7, i % 3]).collect();
        for width in 1..=4 {
            let mut c = Catalogue::new(width, 4);
            for &row in &rows {
                c.push(row);
            }
            for q in rows.chunks(5) {
                for limit in [0, 1, 3, 16, 256] {
                    assert_eq!(brute(&rows, width, q, limit), c.select(4, q, limit, &mut 0));
                }
            }
        }
    }
    #[test]
    #[should_panic(expected = "rebuild after revision")]
    fn old_keys_cannot_serve_a_new_revision() {
        Catalogue::new(2, 1).select(2, &[[0; 4]], 16, &mut 0);
    }
}
