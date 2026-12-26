//! Incremental edits that reproduce the canonical tree.
use super::{
    build::{raise, Builder},
    chunk::{Chunk, Link},
    read::Cursor,
    Key, Shape,
};
use crate::{
    ordered2::store::{Objects, Stage},
    snapshot::{Error, Pin},
};
use std::collections::BTreeMap;

/// New values by key. None removes an entry that must exist.
pub(crate) type Changes = BTreeMap<Key, Option<Vec<u8>>>;

/// Chunks replaced at one level.
struct Replaced {
    old: Vec<Link>,
    new: Vec<Link>,
}
impl Replaced {
    /// The same replacement seen as edits to the parent level.
    fn into_changes(self) -> Changes {
        let mut out: Changes = self.old.iter().map(|l| (l.last, None)).collect();
        for link in self.new {
            if self.old.contains(&link) {
                out.remove(&link.last);
            } else {
                out.insert(link.last, Some(link.encode().to_vec()));
            }
        }
        out
    }
}
/// Replay changes over one level, reading only the chunks they affect.
fn rechunk(
    stage: &mut Stage,
    mut at: Cursor<'_, impl Objects>,
    shape: Shape,
    level: u8,
    changes: Changes,
) -> Result<Replaced, Error> {
    let mut b = Builder::new(shape, level);
    let mut old = vec![];
    let mut todo = changes.into_iter().peekable();
    while let Some((next, _)) = todo.peek() {
        at.seek(next)?;
        loop {
            old.extend(at.link()?);
            for i in 0..at.chunk.len {
                let key = at.chunk.key(i)?;
                while let Some((k, v)) = todo.next_if(|(k, _)| *k < key) {
                    b.push(stage, k, &v.ok_or(Error::Missing)?)?;
                }
                match todo.next_if(|(k, _)| *k == key) {
                    Some((_, Some(v))) => b.push(stage, key, &v)?,
                    Some((_, None)) => {}
                    None => b.push(stage, key, at.chunk.value(i)?)?,
                }
            }
            if at.is_last() {
                for (k, v) in todo.by_ref() {
                    b.push(stage, k, &v.ok_or(Error::Missing)?)?;
                }
                b.flush(stage);
                break;
            }
            // Boundaries depend only on entries since the previous boundary.
            // Ending together means every later chunk is unchanged.
            if b.at_boundary() {
                break;
            }
            at.advance()?;
        }
    }
    Ok(Replaced {
        old,
        new: b.finish(stage),
    })
}
/// Apply changes. The result equals a fresh build of the final map.
pub(crate) fn update(
    stage: &mut Stage,
    store: &impl Objects,
    shape: Shape,
    root: &Pin,
    mut changes: Changes,
) -> Result<Pin, Error> {
    let height = Chunk::open(store.get(root)?, shape)?.level;
    for level in 0..height {
        if changes.is_empty() {
            return Ok(*root);
        }
        let at = Cursor::new(store, shape, root, level)?;
        changes = rechunk(stage, at, shape, level, changes)?.into_changes();
    }
    if changes.is_empty() {
        return Ok(*root);
    }
    let at = Cursor::new(store, shape, root, height)?;
    let top = rechunk(stage, at, shape, height, changes)?.new;
    let root = raise(stage, shape, top, height)?;
    shrink(stage, shape, root)
}
/// Removals can leave a chain of single children above the real root.
fn shrink(stage: &Stage, shape: Shape, mut root: Pin) -> Result<Pin, Error> {
    loop {
        let c = Chunk::open(stage.get(&root)?, shape)?;
        if c.level == 0 || c.len > 1 {
            return Ok(root);
        }
        root = c.link(0)?.pin;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{build::MapBuilder, chunk::Entries, get};
    use super::*;
    use crate::ordered2::{schema::Map, store::Sink, Store};

    /// Updating such a map once went round without end.
    #[test]
    fn a_link_that_promises_more_than_its_chunk_holds_is_refused() {
        let shape = Map::Nodes.shape();
        let store = Store::new();
        let mut stage = Stage::new(&store);
        let mut leaves = MapBuilder::new(shape);
        for id in 1..=200 {
            leaves.push(&mut stage, [10 * id, 0, 0], b"node").unwrap();
        }
        let root = leaves.finish(&mut stage).unwrap();
        let top = Chunk::open(stage.get(&root).unwrap(), shape).unwrap();
        assert!(top.level == 1 && top.len > 2);
        let mut forged = Entries::default();
        for i in 0..top.len {
            let mut key = top.key(i).unwrap();
            key[0] += if i == 0 { 5 } else { 0 };
            forged.push(key, top.value(i).unwrap()).unwrap();
        }
        let mut between = top.key(0).unwrap();
        between[0] += 3;
        let forged = forged.encode(shape, top.level);
        let forged = stage.put(forged);
        let store = stage.seal();
        let mut kept = Store::new();
        kept.attach(store.bytes(), store.pin(), crate::ordered2::Verify::Now)
            .unwrap();
        let mut stage = Stage::new(&kept);
        let changes = Changes::from([(between, Some(b"node".to_vec()))]);
        let updated = update(&mut stage, &kept, shape, &forged, changes);
        assert_eq!(updated, Err(Error::Invalid));
        assert_eq!(get(&kept, shape, &forged, &between), Err(Error::Invalid));
    }
}
