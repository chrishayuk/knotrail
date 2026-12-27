//! An order in which inputs come first, and whose provenance is needed.
use super::{Index, Of, Root};
use crate::{
    compute::{
        meter::Meter,
        order::{self, uses, Heights, Order},
        reach::between,
        Operations, Refusal,
    },
    ordered2::{
        store::Stage,
        tree::{self, Changes, Key, MapBuilder, Opened, Shape},
        wire::WORD,
        Graph, Lookups, Segment, Store,
    },
    Error, Id, Pin,
};
use std::fmt;

pub(super) const HEIGHTS: Shape = Shape {
    tag: b'H',
    width: 1,
};
fn key(id: Id) -> Key {
    [id, 0, 0]
}
/// Twice the height, and one more if somebody needs the provenance, in as few
/// bytes as hold it.
pub(super) fn encode(height: u64, is_heard: bool) -> Result<Vec<u8>, Error> {
    let twice = height.checked_mul(2).ok_or(Error::Limit)?;
    let mut bytes = (twice | u64::from(is_heard)).to_le_bytes().to_vec();
    while bytes.len() > 1 && bytes.last() == Some(&0) {
        bytes.pop();
    }
    Ok(bytes)
}
fn decode(bytes: &[u8]) -> Result<(u64, bool), Error> {
    let mut word = [0; WORD];
    let is_shortest = bytes.len() == 1 || bytes.last().is_some_and(|last| *last != 0);
    if bytes.len() > WORD || !is_shortest {
        return Err(Error::Invalid);
    }
    word[..bytes.len()].copy_from_slice(bytes);
    let both = u64::from_le_bytes(word);
    Ok((both / 2, both % 2 == 1))
}

/// What a session needs to [stop early](crate::compute::Session::skip_provenance),
/// for every occurrence of one graph: a height above those of all undelayed
/// inputs, and whether something depends on its provenance.
///
/// Heights only rise with edits, as they do in a session. So two orders of one
/// graph can differ and both be right.
pub struct OrderIndex<'a> {
    store: &'a Store<'a>,
    pin: Pin,
    root: Root<1>,
    heights: Opened<'a, Store<'a>>,
}
/// Which graph and version it describes. Read the content with its methods.
impl fmt::Debug for OrderIndex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrderIndex")
            .field("state", &crate::Hex(&self.root.state))
            .field("version", &crate::Hex(&self.root.version))
            .finish_non_exhaustive()
    }
}
impl Heights for OrderIndex<'_> {
    fn height(&self, id: Id) -> Result<Option<u64>, Error> {
        Ok(self.at(id)?.map(|(height, _)| height))
    }
    fn is_heard(&self, id: Id) -> Result<bool, Error> {
        Ok(self.at(id)?.is_some_and(|(_, is_heard)| is_heard))
    }
    fn highest(&self) -> u64 {
        self.root.most
    }
    fn count(&self) -> Result<u64, Error> {
        tree::count(self.store, HEIGHTS, &self.root.maps[0])
    }
}
impl<'a> OrderIndex<'a> {
    /// Look at every use of a graph. None if undelayed uses form a cycle.
    pub fn build<O: Operations>(
        ops: &O,
        graph: &Graph<'_>,
    ) -> Result<Option<Index>, Refusal<O::Error>> {
        let Some(order) = Order::of(ops, &Meter::default(), graph)? else {
            return Ok(None);
        };
        let mut stage = Stage::new(graph.store());
        let mut map = MapBuilder::new(HEIGHTS);
        for (id, height, is_heard) in order.iter() {
            map.push(&mut stage, key(id), &encode(height, is_heard)?)?;
        }
        let maps = [map.finish(&mut stage)?];
        let (state, version) = (graph.state(), ops.version());
        let root = Root::new(Of::Order, state, version, order.highest(), maps);
        Ok(Some(Index::seal(stage, &root)))
    }
    /// Open an index of any graph in the same store. This reads its root alone.
    pub fn open(store: &'a Store<'a>, pin: Pin) -> Result<Self, Error> {
        let root: Root<1> = Root::load(store, &pin, Of::Order)?;
        Ok(Self {
            store,
            pin,
            heights: Opened::new(store, HEIGHTS, root.maps[0]),
            root,
        })
    }
    /// What it was opened by.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// The [state](Graph::state) of the graph that it describes.
    pub fn state(&self) -> Pin {
        self.root.state
    }
    /// The version of the operations that it describes.
    pub fn version(&self) -> Pin {
        self.root.version
    }
    /// The height of an occurrence, and whether its provenance is needed.
    pub fn at(&self, id: Id) -> Result<Option<(u64, bool)>, Error> {
        self.heights.get(&key(id))?.map(decode).transpose()
    }
    /// All of it, as a session keeps it.
    pub(in crate::compute) fn order(&self) -> Result<Order, Error> {
        let mut order = Order::default();
        self.heights.scan(&Key::default(), |key, bytes| {
            let (height, is_heard) = decode(bytes)?;
            order.set(key[0], Some(height));
            order.set_heard(key[0], is_heard);
            Ok(true)
        })?;
        order.raise(self.root.most);
        Ok(order)
    }
    /// The index of an edited graph. It changes the heights that it has to, which
    /// is what was edited and sometimes all that rests on it. None if undelayed
    /// uses form a cycle now.
    pub fn follow<O: Operations>(
        &self,
        ops: &O,
        before: &Graph<'_>,
        after: &Graph<'_>,
    ) -> Result<Option<Index>, Refusal<O::Error>> {
        self.root.expect(before.state(), ops.version())?;
        let meter = Meter::default();
        let difference = between(&meter, before, after)?;
        let Some(plan) = order::follow(self, ops, &meter, before, after, &difference)? else {
            return Ok(None);
        };
        let mut changes = Changes::new();
        let mut highest = self.root.most;
        for id in plan.heights.keys().chain(&plan.heard) {
            let old = self.at(*id)?;
            let (height, was_heard) = old.unwrap_or_default();
            let height = plan.heights.get(id).copied().unwrap_or(height);
            highest = highest.max(height);
            let new = (height, was_heard || plan.heard.contains(id));
            if old != Some(new) {
                changes.insert(key(*id), Some(encode(new.0, new.1)?));
            }
        }
        for id in &difference.removed {
            self.at(*id)?.ok_or(Error::Invalid)?;
            changes.insert(key(*id), None);
        }
        let store = after.store();
        let mut stage = Stage::new(store);
        let map = tree::update(&mut stage, store, HEIGHTS, &self.root.maps[0], changes)?;
        let version = self.root.version;
        let root = Root::new(Of::Order, after.state(), version, highest, [map]);
        Ok(Some(Index::seal(stage, &root)))
    }
    /// Require a height for every occurrence of the graph and for nothing else,
    /// each above those of its undelayed inputs, and that whatever a needed
    /// provenance rests on is needed too. This looks at every use.
    pub fn audit<O: Operations>(
        &self,
        ops: &O,
        graph: &Graph<'_>,
    ) -> Result<(), Refusal<O::Error>> {
        self.root.expect(graph.state(), ops.version())?;
        let (meter, lookups) = (Meter::default(), Lookups::new(*graph));
        let mut left = 0;
        // This reads the whole map and proves that its count is right.
        self.heights.scan(&Key::default(), |_, _| {
            left += 1;
            Ok(true)
        })?;
        graph.visit_nodes(|node| {
            let wrong = || Refusal::Graph(Error::Invalid);
            let (height, is_heard) = self.at(node.id)?.ok_or_else(wrong)?;
            left -= 1;
            for each in uses(ops, &meter, &lookups, node.id)? {
                let (below, is_input_heard) = self.at(each.target)?.ok_or_else(wrong)?;
                let is_above = !each.is_undelayed || below < height;
                let is_needed = is_heard || each.is_told;
                if !is_above || (is_needed && !is_input_heard) {
                    return Err(wrong());
                }
            }
            (height <= self.root.most).then_some(()).ok_or_else(wrong)
        })?;
        let is_complete = left == 0 && self.count()? == graph.counts()?.0;
        Ok(is_complete.then_some(()).ok_or(Error::Invalid)?)
    }
    /// Exactly the objects of this index as one segment, for example to keep it
    /// through a compaction.
    pub fn extract(&self) -> Result<Segment, Error> {
        let mut objects = super::Objects::new(self.store, self.pin);
        objects.add(HEIGHTS, &self.root.maps[0])?;
        objects.seal()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_height_has_one_encoding() {
        for height in [0, 1, 127, 128, 1 << 20, u64::MAX / 2] {
            for is_heard in [false, true] {
                let bytes = encode(height, is_heard).unwrap();
                assert_eq!(decode(&bytes), Ok((height, is_heard)));
                let longer = [&bytes[..], &[0]].concat();
                assert_eq!(decode(&longer), Err(Error::Invalid));
            }
        }
        assert_eq!(encode(1 << 63, false), Err(Error::Limit));
        assert_eq!(decode(&[]), Err(Error::Invalid));
    }
}
