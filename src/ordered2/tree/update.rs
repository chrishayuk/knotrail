//! Incremental edits that reproduce the canonical tree.
use super::{
    build::{raise, Builder},
    chunk::{Chunk, Link},
    read::Cursor,
    Key, Shape, WORDS,
};
use crate::{
    ordered2::store::{Objects, Stage},
    Error, Pin,
};
use std::{borrow::Cow, collections::BTreeMap};

/// New values by key. None removes an entry that must exist.
pub(crate) type Changes<'v, const W: usize = WORDS> = BTreeMap<Key<W>, Option<Cow<'v, [u8]>>>;

/// Chunks replaced at one level.
struct Replaced<const W: usize> {
    old: Vec<Link<W>>,
    new: Vec<Link<W>>,
}
impl<const W: usize> Replaced<W> {
    /// The same replacement seen as edits to the parent level.
    fn into_changes(self) -> Changes<'static, W> {
        let mut out: Changes<'static, W> = self.old.iter().map(|l| (l.last, None)).collect();
        let old: BTreeMap<Key<W>, Link<W>> = self.old.iter().map(|l| (l.last, *l)).collect();
        for link in self.new {
            if old.get(&link.last) == Some(&link) {
                out.remove(&link.last);
            } else {
                out.insert(link.last, Some(link.encode().to_vec().into()));
            }
        }
        out
    }
}
/// Replay changes over one level, reading only the chunks they affect.
fn rechunk<const W: usize>(
    stage: &mut Stage,
    mut at: Cursor<'_, impl Objects, W>,
    shape: Shape<W>,
    level: u8,
    changes: Changes<'_, W>,
) -> Result<Replaced<W>, Error> {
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
    let new = b.finish(stage);
    #[cfg(feature = "dense")]
    for link in &new {
        // The first that ends where this one does or later. Both lists are in order.
        let at = old.partition_point(|old: &Link<W>| old.last < link.last);
        if let Some(old) = old.get(at).or(old.last()) {
            stage.replaces(link.pin, old.pin);
        }
    }
    Ok(Replaced { old, new })
}
/// Apply changes. The result equals a fresh build of the final map.
pub(crate) fn update<const W: usize>(
    stage: &mut Stage,
    store: &impl Objects,
    shape: Shape<W>,
    root: &Pin,
    mut changes: Changes<'_, W>,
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
    let made = raise(stage, shape, top, height)?;
    // No link leads to the top, so it was not noted with the others.
    #[cfg(feature = "dense")]
    stage.replaces(made, *root);
    shrink(stage, shape, made)
}
/// Removals can leave a chain of single children above the real root.
fn shrink<const W: usize>(stage: &mut Stage, shape: Shape<W>, mut root: Pin) -> Result<Pin, Error> {
    loop {
        let c = Chunk::open(stage.get(&root)?, shape)?;
        if c.level == 0 || c.len > 1 {
            return Ok(root);
        }
        let below = c.link(0)?.pin;
        stage.discard(&root);
        root = below;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{build::MapBuilder, chunk::Entries, get, scan, Opened};
    use super::*;
    use crate::ordered2::{schema::Map, store::Sink, Store};

    fn admitted(stage: Stage<'_>) -> Store<'static> {
        let segment = stage.seal().0;
        let mut store = Store::new();
        let bytes = segment.bytes().to_vec();
        store
            .attach(bytes, segment.pin(), crate::ordered2::Verify::Now)
            .unwrap();
        store
    }
    fn change(id: u64) -> Changes<'static> {
        Changes::from([([id, 0, 0], Some(b"node".into()))])
    }
    /// Every chunk names the one below it many times over, so a few of them
    /// once stood for more entries than anything could visit.
    #[test]
    fn a_chunk_named_more_than_once_is_refused() {
        let shape = Map::Nodes.shape();
        // With and without links in ascending order.
        for step in [0, 1] {
            let mut stage = Stage::new(Box::leak(Box::new(Store::new())));
            let mut leaf = Entries::default();
            for id in [10, 1000] {
                leaf.push([id, 0, 0], b"node").unwrap();
            }
            let mut pin = stage.put(leaf.encode(shape, 0));
            for level in 1..=12 {
                let mut chunk = Entries::default();
                for i in (0..100).rev() {
                    let last = [1000 - step * i, 0, 0];
                    let link = Link {
                        last,
                        pin,
                        count: 1,
                    };
                    chunk.push(last, &link.encode()).unwrap();
                }
                pin = stage.put(chunk.encode(shape, level));
            }
            let store = admitted(stage);
            for id in [5, 500, 1000, 2000] {
                let updated = update(&mut Stage::new(&store), &store, shape, &pin, change(id));
                assert_eq!(updated, Err(Error::Invalid));
            }
            let all = scan(&store, shape, &pin, &[0; 3], |_, _| Ok(true));
            assert_eq!(all, Err(Error::Invalid));
            let opened = Opened::new(&store, shape, pin);
            assert_eq!(opened.scan(&[0; 3], |_, _| Ok(true)), Err(Error::Invalid));
        }
    }
    /// Two parents share a child, which is the last of one and the first of
    /// the other. Only the end of the parent before can show that.
    #[test]
    fn a_chunk_shared_by_two_parents_is_refused() {
        let shape = Map::Nodes.shape();
        let mut stage = Stage::new(Box::leak(Box::new(Store::new())));
        let mut chunk = |level, entries: &[(u64, Option<Pin>)]| {
            let mut out = Entries::default();
            for (id, pin) in entries {
                let last = [*id, 0, 0];
                let link = pin.map(|pin| {
                    Link {
                        last,
                        pin,
                        count: 1,
                    }
                    .encode()
                    .to_vec()
                });
                out.push(last, &link.unwrap_or_else(|| b"node".to_vec()))
                    .unwrap();
            }
            stage.put(out.encode(shape, level))
        };
        let shared = chunk(0, &[(10, None)]);
        let next = chunk(0, &[(20, None)]);
        let left = chunk(1, &[(10, Some(shared))]);
        let right = chunk(1, &[(10, Some(shared)), (20, Some(next))]);
        // At once below the root, and one level further down, where the
        // parent itself still looks right.
        let near = chunk(2, &[(10, Some(left)), (20, Some(right))]);
        let (left, right) = (
            chunk(2, &[(10, Some(left))]),
            chunk(2, &[(20, Some(right))]),
        );
        let far = chunk(3, &[(10, Some(left)), (20, Some(right))]);
        let store = admitted(stage);
        for root in [near, far] {
            let all = scan(&store, shape, &root, &[0; 3], |_, _| Ok(true));
            assert_eq!(all, Err(Error::Invalid));
        }
    }
    /// Counts come from links, which a forger can choose.
    #[test]
    fn counts_that_do_not_fit_are_refused() {
        let shape = Map::Nodes.shape();
        let mut stage = Stage::new(Box::leak(Box::new(Store::new())));
        let mut sums = Builder::new(shape, 1);
        let link = |id| Link {
            last: [id, 0, 0],
            pin: [1; 32],
            count: u64::MAX,
        };
        // Skip keys that end a chunk, so that both land in the same one.
        let mut keys = (1..).filter(|id| {
            let mut alone = Builder::new(shape, 1);
            alone
                .push(
                    &mut Stage::new(&Store::new()),
                    [*id, 0, 0],
                    &link(*id).encode(),
                )
                .unwrap();
            !alone.at_boundary()
        });
        let mut push = |id| sums.push(&mut stage, [id, 0, 0], &link(id).encode());
        assert_eq!(push(keys.next().unwrap()), Ok(()));
        assert_eq!(push(keys.next().unwrap()), Err(Error::Invalid));
    }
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
        let store = stage.seal().0;
        let mut kept = Store::new();
        kept.attach(store.bytes(), store.pin(), crate::ordered2::Verify::Now)
            .unwrap();
        let mut stage = Stage::new(&kept);
        let changes = Changes::from([(between, Some(b"node".into()))]);
        let updated = update(&mut stage, &kept, shape, &forged, changes);
        assert_eq!(updated, Err(Error::Invalid));
        assert_eq!(get(&kept, shape, &forged, &between), Err(Error::Invalid));
    }
}
