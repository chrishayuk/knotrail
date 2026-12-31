//! A disposable posting index, scoped to a single immutable map environment.
use super::*;
use knotrail::postings::Postings;
use std::cmp::Reverse;
use world::Input;
#[derive(Default)]
pub struct Probes {
    inputs: Option<[Input; 2]>,
    lists: Postings<(Option<u8>, Option<u8>), Reverse<usize>>,
}
fn keys([a, b]: [u8; 2]) -> [(Option<u8>, Option<u8>); 3] {
    [(Some(a), Some(b)), (Some(a), None), (None, Some(b))]
}
fn pair(rows: &[Lesson]) -> [Lesson; 2] {
    let mut rows = rows
        .iter()
        .copied()
        .filter(|r| matches!(r.input, Input::Tile(_, false)));
    [rows.next().unwrap(), rows.next().unwrap()]
}
impl Probes {
    pub fn add(&mut self, p: &Program, id: usize, m: &Maps, cost: &mut Work) {
        let answers = self.inputs.unwrap().map(|x| p.run(m, x, cost));
        for key in keys(answers) {
            assert!(self.lists.insert(key, Reverse(id)));
        }
    }
    pub fn select(&mut self, len: usize, rows: &[Lesson], visits: &mut usize) -> Vec<usize> {
        let examples = pair(rows);
        let inputs = examples.map(|l| l.input);
        assert_eq!(
            *self.inputs.get_or_insert(inputs),
            inputs,
            "probe change requires rebuild"
        );
        let mut hits = vec![];
        for (i, key) in keys(examples.map(Lesson::label)).into_iter().enumerate() {
            if let Some(bucket) = self.lists.bucket(&key) {
                for Reverse(id) in bucket.owners().take(16) {
                    *visits += 1;
                    hits.push((usize::from(i == 0), id));
                }
            }
            if i == 0 && hits.len() == 16 {
                break;
            }
        }
        // A top-16 rule occurs in a top-16 list of its best matching
        // tier, or in the most recent 16 if there are fewer than 16 hits.
        hits.sort_unstable_by(|a, b| b.cmp(a));
        let mut ids = Vec::with_capacity(16);
        for i in hits.into_iter().map(|p| p.1).chain((0..len).rev().take(16)) {
            if !ids.contains(&i) {
                ids.push(i);
            }
            if ids.len() == 16 {
                break;
            }
        }
        ids.sort_unstable();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[should_panic(expected = "probe change requires rebuild")]
    fn probes_are_scoped() {
        let mut p = Probes::default();
        let lab = Lab::new(17);
        let mut rows = lab.panel(Rule::Compose(1, 2), false);
        p.select(0, &rows, &mut 0);
        rows.swap(0, 2);
        p.select(0, &rows, &mut 0);
    }
}
