//! Reading a graph in the order in which it is stored, without keeping what was read.
//!
//! What [`Graph::get`] and its like return borrows the store, so whatever they had to read
//! from a repository stays there. That is right for a few reads and not for all of a large
//! graph. Here everything ends with the call that gets it.
use super::{
    edge::Outgoing,
    schema::{node_key, slot_key, Map, START},
    store::Store,
    tree::{
        chunk::{Chunk, Link},
        Key, Shape,
    },
    view::{Graph, Occurrence},
};
use crate::{Error, Id};
use std::{
    borrow::Cow,
    ops::{Range, RangeInclusive},
    vec,
};

/// How many leaves are read at a time. To begin a transaction of the repository costs more
/// than to read one.
const AHEAD: usize = 32;

/// Something met by [`Graph::visit`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Visited<'a> {
    /// An occurrence. Its uses follow, if it has any.
    Node(Occurrence<'a>),
    /// The next use in the row of the last occurrence.
    Use(Outgoing<'a>),
}

/// Goes through the leaves of a map and holds one, with one chunk of each level above it.
struct Leaves<'s> {
    store: &'s Store<'s>,
    shape: Shape,
    from: Key,
    to: Key,
    /// What is left of the chunk of each level, from the root down.
    path: Vec<(u8, vec::IntoIter<Link>)>,
    /// The last key of all that was read or passed over.
    after: Option<Key>,
    bytes: Cow<'s, [u8]>,
    /// The next leaves below the last chunk of the path, or why they cannot be read.
    ahead: vec::IntoIter<Result<Cow<'s, [u8]>, Error>>,
    /// The entries of the leaf that are left.
    entries: vec::IntoIter<(Key, Range<usize>)>,
}
impl<'s> Leaves<'s> {
    fn new(g: &Graph<'s>, map: Map, (from, to): (Key, Key)) -> Result<Self, Error> {
        let mut leaves = Self {
            store: g.store(),
            shape: map.shape(),
            from,
            to,
            path: vec![],
            after: None,
            bytes: Cow::Borrowed(&[]),
            ahead: vec![].into_iter(),
            entries: vec![].into_iter(),
        };
        for root in leaves.store.once(&[g.roots()[map]]) {
            leaves.enter(root?, None)?;
        }
        Ok(leaves)
    }
    /// Take a chunk. As [`Chunk::below`], this makes sure that no forged map can lead to
    /// the same keys twice.
    fn enter(&mut self, bytes: Cow<'s, [u8]>, expected: Option<(u8, Key)>) -> Result<(), Error> {
        let c = Chunk::open(&bytes, self.shape)?;
        if let Some((level, last)) = expected {
            let is_next = c.len > 0
                && c.level == level
                && self.after < Some(c.key(0)?)
                && c.key(c.len - 1)? == last;
            is_next.then_some(()).ok_or(Error::Invalid)?;
        }
        let first = c.lower(&self.from)?;
        if first > 0 {
            self.after = Some(c.key(first - 1)?);
        }
        if c.level > 0 {
            let links = (first..c.len).map(|i| c.link(i));
            let links = links.collect::<Result<Vec<_>, _>>()?;
            self.path.push((c.level, links.into_iter()));
            return Ok(());
        }
        let entries = (first..c.len).map(|i| Ok((c.key(i)?, c.span(i)?)));
        self.entries = entries.collect::<Result<Vec<_>, Error>>()?.into_iter();
        self.bytes = bytes;
        Ok(())
    }
    /// The next key. The bytes of its value are [`Leaves::value`] until this is asked again.
    fn next(&mut self) -> Result<Option<(Key, Range<usize>)>, Error> {
        loop {
            if let Some((key, value)) = self.entries.next() {
                if self.after.replace(key) >= Some(key) {
                    return Err(Error::Invalid);
                }
                return Ok(Some((key, value)));
            }
            let Some((level, links)) = self.path.last_mut() else {
                return Ok(None);
            };
            let below = *level - 1;
            if self.ahead.len() == 0 {
                let left = links.as_slice();
                // A leaf is wanted unless the one before it goes to the end.
                let is_wanted = |i: &usize| *i == 0 || left[i - 1].last < self.to;
                let most = if below == 0 { AHEAD } else { 1 }.min(left.len());
                let ids: Vec<_> = (0..most)
                    .take_while(is_wanted)
                    .map(|i| left[i].pin)
                    .collect();
                self.ahead = self.store.once(&ids).into_iter();
            }
            match links.next().zip(self.ahead.next()) {
                Some((link, bytes)) => self.enter(bytes?, Some((below, link.last)))?,
                None => _ = self.path.pop(),
            }
        }
    }
    fn value(&self, at: Range<usize>) -> &[u8] {
        &self.bytes[at]
    }
}
impl Graph<'_> {
    /// Every entry of a map in order, without keeping what was read.
    pub(crate) fn pass(
        &self,
        map: Map,
        mut each: impl FnMut(Key, &[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let store = self.store();
        let all = (START, [u64::MAX; 3]);
        let mut entries = store.explain(map, Leaves::new(self, map, all))?;
        while let Some((key, at)) = store.explain(map, entries.next())? {
            each(key, entries.value(at))?;
        }
        Ok(())
    }
    /// Every use in stored order, without the occurrences. As [`Self::visit`], this keeps
    /// nothing.
    #[cfg(feature = "dense")]
    pub(crate) fn visit_uses(
        &self,
        mut each: impl FnMut(Outgoing<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let all = (slot_key(0, 0), slot_key(Id::MAX, usize::MAX));
        let mut uses = Leaves::new(self, Map::Forward, all)?;
        while let Some((key, value)) = uses.next()? {
            each(Outgoing::decode(key, uses.value(value))?)?;
        }
        Ok(())
    }
    /// Visit every occurrence whose identity is in a range, in ascending order, and after
    /// each its uses in slot order. An error of the callback ends it.
    ///
    /// **This keeps no object that it reads,** if the store reads from a repository
    /// ([`Repository::load`] with [`Verify::OnRead`]). What stays are the directories of the
    /// segments, 48 bytes for each object. [`Store::hold_at_most`] limits these too, and then
    /// the memory does not grow with the graph, but more is read. It reads each chunk once,
    /// where a [`Graph::get`] for every identity searches from the root each time. Ranges that
    /// do not overlap can be visited on several threads. A store reads
    /// from its repository on eight of them at once at most.
    ///
    /// Every object is compared with its digest according to the policy of its segment. If
    /// one is damaged or cannot be read, the visit ends there with the error that a single
    /// read has. **What was met before is right and not complete,** so use it only after `Ok`. A
    /// use whose owner does not exist is refused as [`Error::Invalid`]. That it names an
    /// existing target is a question for [`audit`](super::audit).
    ///
    /// To see that the range has ended, it can read the chunk after it. **So damage just behind
    /// the range can end a visit too,** after everything in the range was met.
    ///
    /// [`Repository::load`]: super::Repository::load
    /// [`Verify::OnRead`]: super::Verify::OnRead
    pub fn visit<E: From<Error>>(
        &self,
        ids: RangeInclusive<Id>,
        mut each: impl FnMut(Visited<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        if ids.is_empty() {
            return Ok(());
        }
        let (from, to) = ids.into_inner();
        let is_wanted = |entry: &(Key, _)| entry.0[0] <= to;
        let mut nodes = Leaves::new(self, Map::Nodes, (node_key(from), node_key(to)))?;
        let mut uses = Leaves::new(
            self,
            Map::Forward,
            (slot_key(from, 0), slot_key(to, usize::MAX)),
        )?;
        let mut next = uses.next()?.filter(is_wanted);
        while let Some((key, at)) = nodes.next()?.filter(is_wanted) {
            each(Visited::Node(Occurrence::decode(key, nodes.value(at))?))?;
            let mut slot = 0;
            while let Some((of, at)) = next.take_if(|(of, _)| of[0] <= key[0]) {
                if of != slot_key(key[0], slot) {
                    return Err(Error::Invalid.into());
                }
                each(Visited::Use(Outgoing::decode(of, uses.value(at))?))?;
                slot += 1;
                next = uses.next()?.filter(is_wanted);
            }
        }
        match next {
            None => Ok(()),
            Some(_) => Err(Error::Invalid.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ordered2::{commit, Body, EdgeDecl, Edit},
        Pin,
    };

    const NODES: Id = 4_000;
    /// Rows that are empty, short, and longer than a chunk.
    fn graph(store: &mut Store<'_>) -> Pin {
        let body = |id: Id| Body::new("Op", id, &[]).unwrap();
        let ids = || (1..=NODES).map(|n| n * 3);
        let mut edits: Vec<_> = ids().map(|id| Edit::PutNode(id, body(id))).collect();
        let mut edge = 0;
        for id in ids() {
            let len = [0, 1, 0, 4, 2, 300][if id % 700 == 0 {
                5
            } else {
                id as usize / 3 % 5
            }];
            let row = (0..len).map(|slot| {
                edge += 1;
                EdgeDecl {
                    id: edge,
                    target: ((id * 7 + slot) % NODES + 1) * 3,
                    port: slot as u32,
                    weight: 1.0,
                    body: body(id),
                }
            });
            edits.push(Edit::SetRow(id, row.collect()));
        }
        commit(store, &[], &edits).unwrap().admit(store).unwrap()
    }
    #[test]
    fn a_visit_meets_what_single_reads_find() {
        let mut store = Store::new();
        let tip = graph(&mut store);
        let g = Graph::open(&store, tip).unwrap();
        let ranges = [(0, Id::MAX), (1, 2), (3, 3), (1000, 7000), (6999, 7001)];
        for (from, to) in ranges
            .into_iter()
            .chain([(12_000, 12_000), (12_001, Id::MAX)])
        {
            let mut expected = vec![];
            for node in g.nodes().unwrap() {
                if (from..=to).contains(&node.id) {
                    expected.push(format!("{:?}", Visited::Node(node)));
                    let row = g.row(node.id).unwrap();
                    expected.extend(row.uses().iter().map(|u| format!("{:?}", Visited::Use(*u))));
                }
            }
            let mut met = vec![];
            g.visit(from..=to, |step| {
                met.push(format!("{step:?}"));
                Ok::<_, Error>(())
            })
            .unwrap();
            assert!(met == expected, "{from} {to}");
        }
    }
    #[test]
    fn a_pass_meets_every_entry_of_every_map() {
        let mut store = Store::new();
        let tip = graph(&mut store);
        let g = Graph::open(&store, tip).unwrap();
        for map in Map::ALL {
            let (mut expected, mut met) = (vec![], vec![]);
            g.scan(map, &START, |key, value| {
                expected.push((key, value.to_vec()));
                Ok(true)
            })
            .unwrap();
            g.pass(map, |key, value| {
                met.push((key, value.to_vec()));
                Ok(())
            })
            .unwrap();
            assert!(met == expected && !met.is_empty());
        }
    }
    #[test]
    fn the_callback_can_end_it() {
        let mut store = Store::new();
        let tip = graph(&mut store);
        let g = Graph::open(&store, tip).unwrap();
        let mut left = 10;
        let ended = g.visit(0..=Id::MAX, |_| {
            left -= 1;
            if left == 0 {
                Err(Error::Limit)
            } else {
                Ok(())
            }
        });
        assert_eq!((ended, left), (Err(Error::Limit), 0));
        let empty = commit(&Store::new(), &[], &[]).unwrap();
        let mut store = Store::new();
        let tip = empty.admit(&mut store).unwrap();
        let none = |_: Visited<'_>| -> Result<(), Error> { panic!("nothing is there") };
        Graph::open(&store, tip)
            .unwrap()
            .visit(0..=Id::MAX, none)
            .unwrap();
    }
}
