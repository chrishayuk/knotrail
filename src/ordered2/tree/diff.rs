//! Comparison that never opens a chunk both maps contain.
use super::{chunk::Chunk, Key, Shape, WORDS};
use crate::{ordered2::store::Objects, Error, Pin};
use std::collections::BTreeMap;

/// One key whose value differs. A side without the key is None.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Delta<'a, const W: usize = WORDS> {
    pub key: Key<W>,
    pub before: Option<&'a [u8]>,
    pub after: Option<&'a [u8]>,
}
/// Replace chunks at a level by links to their children.
fn split<const W: usize>(
    side: &mut Vec<Chunk<'_, W>>,
    level: u8,
) -> Result<BTreeMap<Pin, super::chunk::Link<W>>, Error> {
    let mut links = BTreeMap::new();
    for c in side.extract_if(.., |c| c.level == level) {
        for i in 0..c.len {
            let link = c.link(i)?;
            links.insert(link.pin, link);
        }
    }
    Ok(links)
}
/// Every key whose value differs. The gate is asked before the entries of a
/// chunk are looked at, with their number, and can end the comparison. For a
/// chunk that only leads to others it is asked with zero.
pub(crate) fn diff<'a, S: Objects, E: From<Error>, const W: usize>(
    store: &'a S,
    shape: Shape<W>,
    before: &Pin,
    after: &Pin,
    gate: &mut impl FnMut(usize) -> Result<(), E>,
) -> Result<Vec<Delta<'a, W>>, E> {
    if before == after {
        return Ok(vec![]);
    }
    let mut pass = |c: &Chunk<'_, W>| gate(if c.level == 0 { c.len } else { 0 });
    let mut a = vec![Chunk::open(store.get(before)?, shape)?];
    let mut b = vec![Chunk::open(store.get(after)?, shape)?];
    // Lower the highest remaining level on both sides, dropping shared links.
    a.iter().chain(&b).try_for_each(&mut pass)?;
    while let Some(level) = a.iter().chain(&b).map(|c| c.level).max().filter(|l| *l > 0) {
        let (x, y) = (split(&mut a, level)?, split(&mut b, level)?);
        for (side, mine, other) in [(&mut a, &x, &y), (&mut b, &y, &x)] {
            for (_, link) in mine.iter().filter(|(pin, _)| !other.contains_key(*pin)) {
                let child = Chunk::child(store, link, shape, level - 1)?;
                pass(&child)?;
                side.push(child);
            }
        }
    }
    let mut out = BTreeMap::new();
    for c in a {
        for i in 0..c.len {
            let (key, before) = (c.key(i)?, Some(c.value(i)?));
            let after = None;
            out.insert(key, Delta { key, before, after });
        }
    }
    for c in b {
        for i in 0..c.len {
            let key = c.key(i)?;
            let entry = out.entry(key).or_insert(Delta {
                key,
                before: None,
                after: None,
            });
            entry.after = Some(c.value(i)?);
        }
    }
    let differs = |d: &Delta<'_, W>| d.before != d.after;
    Ok(out.into_values().filter(differs).collect())
}
