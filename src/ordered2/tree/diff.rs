//! Comparison that never opens a chunk both maps contain.
use super::{chunk::Chunk, Key, Shape};
use crate::{
    ordered2::store::Objects,
    snapshot::{Error, Pin},
};
use std::collections::BTreeMap;

/// One key whose value differs. A side without the key is None.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Delta<'a> {
    pub key: Key,
    pub before: Option<&'a [u8]>,
    pub after: Option<&'a [u8]>,
}
/// Replace chunks at a level by links to their children.
fn split<'a>(
    side: &mut Vec<Chunk<'a>>,
    level: u8,
) -> Result<BTreeMap<Pin, super::chunk::Link>, Error> {
    let mut links = BTreeMap::new();
    for c in side.extract_if(.., |c| c.level == level) {
        for i in 0..c.len {
            let link = c.link(i)?;
            links.insert(link.pin, link);
        }
    }
    Ok(links)
}
pub(crate) fn diff<'a, S: Objects>(
    store: &'a S,
    shape: Shape,
    before: &Pin,
    after: &Pin,
) -> Result<Vec<Delta<'a>>, Error> {
    if before == after {
        return Ok(vec![]);
    }
    let mut a = vec![Chunk::open(store.get(before)?, shape)?];
    let mut b = vec![Chunk::open(store.get(after)?, shape)?];
    // Lower the highest remaining level on both sides, dropping shared links.
    while let Some(level) = a.iter().chain(&b).map(|c| c.level).max().filter(|l| *l > 0) {
        let (x, y) = (split(&mut a, level)?, split(&mut b, level)?);
        for (side, mine, other) in [(&mut a, &x, &y), (&mut b, &y, &x)] {
            for (_, link) in mine.iter().filter(|(pin, _)| !other.contains_key(*pin)) {
                side.push(Chunk::child(store, link, shape, level - 1)?);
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
    Ok(out.into_values().filter(|d| d.before != d.after).collect())
}
