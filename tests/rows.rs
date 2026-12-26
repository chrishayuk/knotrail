//! Rows and names against plain lists.
use knotrail::{
    compact::keep,
    names::{Names, Stamp},
    rows::{Rows, WrongWidth},
};

struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % below
    }
}

#[test]
fn rows_match_a_plain_list_and_every_change_can_be_undone() {
    const WIDTH: usize = 3;
    for seed in 0..200 {
        let mut r = Random(seed);
        let mut rows = Rows::new(WIDTH);
        let mut plain: Vec<(usize, [u64; WIDTH])> = vec![];
        for _ in 0..60 {
            let owner = r.next(12) as usize;
            let before = rows.clone();
            match r.next(6) {
                0 => {
                    // Close a region: owners from here on are renumbered.
                    let start = r.next(12) as usize;
                    // Its rows have to be the last ones.
                    let first = plain.iter().position(|p| p.0 >= start);
                    let first = first.unwrap_or(plain.len());
                    if plain[first..].iter().any(|p| p.0 < start) {
                        continue;
                    }
                    let kept: Vec<_> = (start..12).filter(|_| r.next(2) == 0).collect();
                    let new = keep(start..12, &kept, |_, _| ()).unwrap();
                    rows.rename_from(first, |o| new.get(o));
                    let renamed = plain.iter().filter_map(|p| Some((new.get(p.0)?, p.1)));
                    plain = renamed.collect();
                }
                1 => {
                    assert_eq!(rows.set(owner, &[1; WIDTH + 1]), Err(WrongWidth));
                    assert_eq!(rows, before);
                    assert_eq!(rows.pop(), plain.pop().map(|p| p.0));
                }
                _ => {
                    let values = [0; WIDTH].map(|_| r.next(100));
                    let is_new = rows.set(owner, &values).unwrap();
                    let old = plain.iter_mut().find(|p| p.0 == owner);
                    assert_eq!(is_new, old.is_none());
                    if r.next(3) == 0 {
                        match old {
                            Some(old) => assert_eq!(rows.set(owner, &old.1), Ok(false)),
                            None => assert_eq!(rows.pop(), Some(owner)),
                        }
                        assert_eq!(rows, before);
                    } else if let Some(old) = old {
                        old.1 = values;
                    } else {
                        plain.push((owner, values));
                    }
                }
            }
            assert!(rows.iter().eq(plain.iter().map(|p| (p.0, &p.1[..]))));
            for owner in 0..12 {
                let at = plain.iter().position(|p| p.0 == owner);
                assert_eq!(rows.position(&owner), at);
                assert_eq!(rows.of(&owner), at.map(|at| &plain[at].1[..]));
            }
        }
    }
}

#[test]
fn a_stamp_is_known_exactly_where_its_numbers_kept_their_meaning() {
    /// Names with the number of their arrival, which no two share.
    type Plain = Vec<(String, u64)>;
    for seed in 0..200 {
        let (mut r, mut arrivals) = (Random(seed), 0);
        let mut lists = vec![(Names::new(), Plain::new())];
        let mut stamps: Vec<(Stamp, Plain)> = vec![];
        for _ in 0..60 {
            let i = r.next(lists.len() as u64) as usize;
            let (names, plain) = &mut lists[i];
            match r.next(8) {
                0 => {
                    let count = r.next(6) as usize;
                    names.truncate(count);
                    plain.truncate(count);
                }
                1 => stamps.push((names.stamp(), plain.clone())),
                2 => {
                    let copy = (names.clone(), plain.clone());
                    lists.push(copy);
                }
                _ => {
                    let name = r.next(8).to_string();
                    let known = plain.iter().position(|p| p.0 == name);
                    assert_eq!(names.get(&name), known);
                    let number = names.number(&name);
                    assert_eq!(number, known.unwrap_or(plain.len()));
                    if known.is_none() {
                        arrivals += 1;
                        plain.push((name, arrivals));
                    }
                }
            }
            for (names, plain) in &lists {
                assert_eq!(names.len(), plain.len());
                let same = |(n, p): (usize, &(String, u64))| names.name(n) == Some(&p.0);
                assert!(plain.iter().enumerate().all(same));
                assert_eq!(names.name(plain.len()), None);
                for (stamp, then) in &stamps {
                    assert_eq!(names.is_known(stamp), plain.starts_with(then));
                }
            }
        }
    }
}

#[test]
fn a_refused_rename_changes_nothing() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let mut rows = Rows::new(1);
    for (owner, value) in [('a', 1), ('b', 2), ('c', 3)] {
        rows.set(owner, &[value]).unwrap();
    }
    let before = rows.clone();
    let names: [fn(char) -> Option<char>; 3] = [
        // An owner before the given position.
        |_| Some('a'),
        // The same new owner twice.
        |_| Some('d'),
        |owner| (owner == 'b').then_some('d').or_else(|| panic!("no name")),
    ];
    for name in names {
        let outcome = catch_unwind(AssertUnwindSafe(|| rows.rename_from(1, name)));
        assert!(outcome.is_err());
        assert_eq!(rows, before);
    }
    rows.rename_from(1, |owner| Some(if owner == 'b' { 'c' } else { 'b' }));
    assert_eq!(rows.owners(), ['a', 'c', 'b']);
    assert_eq!(rows.of(&'b'), Some(&[3][..]));
}
