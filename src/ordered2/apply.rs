//! Turn a batch of edits into canonical map changes.
use super::{
    edge::{EdgeDecl, Outgoing},
    edit::Edit,
    record::Body,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots},
    store::Stage,
    tree::{self, Changes, MapBuilder},
    view::Graph,
};
use crate::{Error, Id};
use std::{
    borrow::Cow,
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
};

/// Apply edits in order, then judge only the final state. Every reference
/// must resolve and every edge ID must keep its owner.
pub(crate) fn apply(
    stage: &mut Stage<'_>,
    base: &Graph<'_>,
    edits: &[Edit],
) -> Result<Roots, Error> {
    let mut draft = Draft::new(base);
    edits.iter().try_for_each(|e| draft.edit(e))?;
    draft.check()?;
    let mut changes = draft.changes()?;
    Roots::try_from_fn(|map| {
        let changes = std::mem::take(&mut changes[map as usize]);
        let root = &base.roots()[map];
        tree::update(stage, base.store(), map.shape(), root, changes)
    })
}
/// The same for the first graph of a history. There is nothing to compare with, so each
/// map is built in the order of its keys instead of from a list of all changes.
pub(crate) fn begin(
    stage: &mut Stage<'_>,
    empty: &Graph<'_>,
    edits: &[Edit],
) -> Result<Roots, Error> {
    let mut draft = Draft::new(empty);
    edits.iter().try_for_each(|e| draft.edit(e))?;
    draft.check()?;
    let Draft { nodes, rows, .. } = draft;
    Roots::try_from_fn(|map| {
        let mut out = MapBuilder::new(map.shape());
        match map {
            Map::Nodes => {
                for (id, body) in &nodes {
                    if let Some(body) = body {
                        out.push(stage, node_key(*id), body.as_bytes())?;
                    }
                }
            }
            Map::Forward => {
                for (&owner, row) in &rows {
                    for (slot, edge) in row.after.iter().enumerate() {
                        out.push(stage, slot_key(owner, slot), &edge.encode()?)?;
                    }
                }
            }
            Map::Reverse => {
                let mut uses: Vec<_> = uses(&rows).map(|(o, e)| (e.target, o, e.id)).collect();
                uses.sort_unstable();
                for (target, owner, edge) in uses {
                    out.push(stage, use_key(target, owner, edge), &[])?;
                }
            }
            Map::Edges => {
                let mut uses: Vec<_> = uses(&rows).map(|(o, e)| (e.id, o)).collect();
                uses.sort_unstable();
                for (edge, owner) in uses {
                    out.push(stage, edge_key(edge), &owner.to_le_bytes())?;
                }
            }
        }
        out.finish(stage)
    })
}
/// Every use of the final rows with its owner.
fn uses<'r>(rows: &'r BTreeMap<Id, Touched<'_, '_>>) -> impl Iterator<Item = (Id, &'r EdgeDecl)> {
    let all = rows.iter();
    all.flat_map(|(&owner, row)| row.after.iter().map(move |edge| (owner, &**edge)))
}
/// Final declarations and rows of everything a batch touches. What the batch
/// declares is borrowed from it, since a first commit can be a whole graph.
struct Draft<'g, 'a, 'e> {
    base: &'g Graph<'a>,
    /// None marks a removed occurrence.
    nodes: BTreeMap<Id, Option<&'e Body>>,
    rows: BTreeMap<Id, Touched<'a, 'e>>,
}
struct Touched<'a, 'e> {
    before: Vec<Outgoing<'a>>,
    after: Vec<Cow<'e, EdgeDecl>>,
}
impl<'g, 'a, 'e> Draft<'g, 'a, 'e> {
    fn new(base: &'g Graph<'a>) -> Self {
        Self {
            base,
            nodes: BTreeMap::new(),
            rows: BTreeMap::new(),
        }
    }
    fn edit(&mut self, edit: &'e Edit) -> Result<(), Error> {
        match edit {
            Edit::PutNode(0, _) | Edit::SetRow(0, _) | Edit::InsertEdge(0, ..) => {
                return Err(Error::Invalid);
            }
            Edit::PutNode(id, body) => {
                self.nodes.insert(*id, Some(body));
            }
            Edit::RemoveNode(id) => {
                self.require(*id)?;
                self.nodes.insert(*id, None);
            }
            Edit::InsertEdge(owner, slot, edge) => {
                let row = self.row(*owner)?;
                if *slot > row.len() {
                    return Err(Error::Invalid);
                }
                row.insert(*slot, Cow::Borrowed(edge));
            }
            Edit::ReplaceEdge(edge) => {
                let (row, slot) = self.locate(edge.id)?;
                row[slot] = Cow::Borrowed(edge);
            }
            Edit::RemoveEdge(id) => {
                let (row, slot) = self.locate(*id)?;
                row.remove(slot);
            }
            Edit::SetRow(owner, row) => {
                *self.row(*owner)? = row.iter().map(Cow::Borrowed).collect();
            }
        }
        Ok(())
    }
    fn row(&mut self, owner: Id) -> Result<&mut Vec<Cow<'e, EdgeDecl>>, Error> {
        let touched = match self.rows.entry(owner) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let before = self.base.uses(owner)?;
                let after = before.iter().map(|u| Cow::Owned(u.declaration())).collect();
                e.insert(Touched { before, after })
            }
        };
        Ok(&mut touched.after)
    }
    /// The current row and slot of a use, including uses this batch inserted.
    fn locate(&mut self, id: Id) -> Result<(&mut Vec<Cow<'e, EdgeDecl>>, usize), Error> {
        if let Some(owner) = self.base.owner(id)? {
            self.row(owner)?;
        }
        self.rows
            .values_mut()
            .find_map(|t| {
                let slot = t.after.iter().position(|e| e.id == id)?;
                Some((&mut t.after, slot))
            })
            .ok_or(Error::Missing)
    }
    fn exists(&self, id: Id) -> Result<bool, Error> {
        match self.nodes.get(&id) {
            Some(node) => Ok(node.is_some()),
            None => self.base.contains(id),
        }
    }
    fn require(&self, id: Id) -> Result<(), Error> {
        self.exists(id)?.then_some(()).ok_or(Error::Missing)
    }
    fn check(&self) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        for (&owner, row) in &self.rows {
            if !row.after.is_empty() {
                self.require(owner)?;
            }
            for edge in &row.after {
                let elsewhere = self.base.owner(edge.id)?.is_some_and(|o| o != owner);
                if elsewhere || !ids.insert(edge.id) {
                    return Err(Error::Invalid);
                }
                self.require(edge.target)?;
            }
        }
        let mut removed = self.nodes.iter().filter(|(_, body)| body.is_none());
        removed.try_for_each(|(id, _)| self.check_removed(*id))
    }
    /// Rows this batch touched were already checked for dangling targets, so
    /// only an untouched row can still hold a removed occurrence.
    fn check_removed(&self, id: Id) -> Result<(), Error> {
        let mut held = !self.rows.contains_key(&id) && !self.base.uses(id)?.is_empty();
        self.base.scan_incoming(id, |i| {
            held |= !self.rows.contains_key(&i.owner);
            !held
        })?;
        (!held).then_some(()).ok_or(Error::Missing)
    }
    /// Net changes per map, in [`Map::ALL`] order.
    fn changes(self) -> Result<[Changes<'e>; Map::ALL.len()], Error> {
        let mut out: [Changes<'e>; Map::ALL.len()] = Default::default();
        let [nodes, forward, reverse, edges] = &mut out;
        for (id, body) in self.nodes {
            nodes.insert(node_key(id), body.map(|b| b.as_bytes().into()));
        }
        // Clear every old entry first. A later insertion of the same key wins.
        for (&owner, row) in &self.rows {
            for u in &row.before {
                forward.insert(slot_key(owner, u.slot), None);
                reverse.insert(use_key(u.target, owner, u.id), None);
                edges.insert(edge_key(u.id), None);
            }
        }
        for (&owner, row) in &self.rows {
            for (slot, edge) in row.after.iter().enumerate() {
                forward.insert(slot_key(owner, slot), Some(edge.encode()?.into()));
                reverse.insert(
                    use_key(edge.target, owner, edge.id),
                    Some(Cow::Borrowed(&[])),
                );
                edges.insert(edge_key(edge.id), Some(owner.to_le_bytes().to_vec().into()));
            }
        }
        for (map, changes) in Map::ALL.into_iter().zip(&mut out) {
            drop_unchanged(self.base, map, changes)?;
        }
        Ok(out)
    }
}
/// Entries that end where they began must not touch any chunk.
fn drop_unchanged(base: &Graph<'_>, map: Map, changes: &mut Changes<'_>) -> Result<(), Error> {
    let mut error = None;
    changes.retain(|key, value| match base.lookup(map, key) {
        Ok(old) => old != value.as_deref(),
        Err(e) => {
            error = Some(e);
            true
        }
    });
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{assemble::Assembler, commit::Commit, edit, store::Store};

    /// A small generator, so that a failure can be repeated.
    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
        fn edge(&mut self, ids: u64) -> EdgeDecl {
            EdgeDecl {
                id: self.below(60),
                target: 1 + self.below(ids),
                port: 0,
                weight: 1.0,
                body: Body::new("USES", 1, &[]).unwrap(),
            }
        }
        fn edit(&mut self, ids: u64) -> Edit {
            let id = 1 + self.below(ids);
            match self.below(8) {
                0..=2 => Edit::PutNode(id, Body::new("Op", id, &[]).unwrap()),
                3 => Edit::RemoveNode(id),
                4 => Edit::SetRow(id, (0..self.below(4)).map(|_| self.edge(ids)).collect()),
                5 => Edit::RemoveEdge(self.below(60)),
                6 => Edit::ReplaceEdge(self.edge(ids)),
                _ => Edit::InsertEdge(id, self.below(2) as usize, self.edge(ids)),
            }
        }
    }
    /// The first graph is built another way than later ones, and has to be the same graph
    /// or the same refusal, made of the same objects.
    #[test]
    fn a_first_graph_is_what_the_same_edits_make_of_an_empty_one() {
        let mut scratch = Store::new();
        let mut stage = Stage::new(&scratch);
        let nothing = Assembler::new().finish(&mut stage).unwrap();
        let none = edit::encode(&[]).unwrap();
        let origin = Commit::seal(stage, &[], &nothing, none)
            .admit(&mut scratch)
            .unwrap();
        let empty = Graph::open(&scratch, origin).unwrap();
        let (mut random, mut good, mut refused) = (Random(42), 0, 0);
        for _ in 0..4000 {
            let ids = 1 + random.below(8);
            let mut edits: Vec<_> = (1..=ids)
                .map(|id| Edit::PutNode(id, Body::new("Op", id, &[]).unwrap()))
                .collect();
            edits.extend((0..random.below(6)).map(|_| random.edit(ids)));
            let mut stages = [Stage::new(&scratch), Stage::new(&scratch)];
            let [first, later] = &mut stages;
            let made = begin(first, &empty, &edits);
            assert_eq!(made, apply(later, &empty, &edits), "{edits:?}");
            match made {
                Ok(_) => good += 1,
                Err(_) => refused += 1,
            }
            let [first, later] = stages.map(|stage| stage.seal().0);
            if made.is_ok() {
                assert_eq!(first, later, "{edits:?}");
            }
        }
        assert!(good > 500 && refused > 500, "{good} {refused}");
    }
}
