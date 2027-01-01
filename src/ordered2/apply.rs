//! Turn a batch of edits into canonical map changes.
use super::{
    edge::{EdgeDecl, Outgoing},
    edit::Edit,
    record::Body,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots},
    store::{Objects, Stage},
    tree::{self, Changes, MapBuilder},
    view::Graph,
};
#[cfg(feature = "dense")]
use crate::Pin;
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
        let (root, store) = (&base.roots()[map], base.store());
        if changes.is_empty() && store.may_lack(map) {
            return Ok(*root);
        }
        store.explain(map, tree::update(stage, store, map.shape(), root, changes))
    })
}
/// Apply edits to a graph whose indexes are left out, and give the roots of its occurrences
/// and rows alone. Both indexes follow from those. The same is refused as with them.
///
/// What an index would say is found by one walk through all uses, which keeps only what the
/// edits ask for.
#[cfg(feature = "dense")]
pub(crate) fn apply_bare(
    stage: &mut Stage<'_>,
    base: &Graph<'_>,
    edits: &[Edit],
) -> Result<[Pin; 2], Error> {
    let mut draft = Draft::new(base);
    draft.found = Some(Found::look(base, edits)?);
    edits.iter().try_for_each(|e| draft.edit(e))?;
    draft.check()?;
    let [nodes, forward, ..] = draft.changes()?;
    let mut update = |map: Map, changes| {
        tree::update(
            stage,
            base.store(),
            map.shape(),
            &base.roots()[map],
            changes,
        )
    };
    Ok([update(Map::Nodes, nodes)?, update(Map::Forward, forward)?])
}
/// What the indexes of a graph say about the uses and occurrences that some edits name.
struct Found {
    owners: BTreeMap<Id, Id>,
    /// Consumers of what is removed.
    incoming: BTreeMap<Id, BTreeSet<Id>>,
}
impl Found {
    #[cfg(feature = "dense")]
    fn look(base: &Graph<'_>, edits: &[Edit]) -> Result<Self, Error> {
        let (mut uses, mut removed) = (BTreeSet::new(), BTreeSet::new());
        for edit in edits {
            match edit {
                Edit::PutNode(..) => {}
                Edit::RemoveNode(id) => _ = removed.insert(*id),
                Edit::InsertEdge(_, _, edge) | Edit::ReplaceEdge(edge) => {
                    uses.insert(edge.id);
                }
                Edit::RemoveEdge(id) => _ = uses.insert(*id),
                Edit::SetRow(_, row) => uses.extend(row.iter().map(|edge| edge.id)),
            }
        }
        let mut found = Self {
            owners: BTreeMap::new(),
            incoming: BTreeMap::new(),
        };
        if uses.is_empty() && removed.is_empty() {
            return Ok(found);
        }
        base.visit_uses(|u| {
            if uses.contains(&u.id) {
                found.owners.insert(u.id, u.owner);
            }
            if removed.contains(&u.target) {
                found.incoming.entry(u.target).or_default().insert(u.owner);
            }
            Ok(())
        })?;
        Ok(found)
    }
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
        let root = out.finish(stage)?;
        // The store can have this chunk already, and then its own copy is what counts. If
        // that is damaged, a commit that names it could never be read.
        if root != empty.roots()[map] {
            stage.get(&root)?;
        }
        Ok(root)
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
    /// Instead of the indexes, if they are left out.
    found: Option<Found>,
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
            found: None,
            nodes: BTreeMap::new(),
            rows: BTreeMap::new(),
        }
    }
    /// Which occurrence has a use in the graph below.
    fn owner(&self, edge: Id) -> Result<Option<Id>, Error> {
        match &self.found {
            Some(found) => Ok(found.owners.get(&edge).copied()),
            None => self.base.owner(edge),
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
        if let Some(owner) = self.owner(id)? {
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
            // What the row had already belongs to it, and its targets were there. That is so in
            // every graph that passes an audit, and this does not ask the indexes again.
            let had: BTreeMap<Id, Id> = row.before.iter().map(|u| (u.id, u.target)).collect();
            for edge in &row.after {
                if had.get(&edge.id) == Some(&edge.target) {
                    if !ids.insert(edge.id) {
                        return Err(Error::Invalid);
                    }
                    if matches!(self.nodes.get(&edge.target), Some(None)) {
                        return Err(Error::Missing);
                    }
                    continue;
                }
                let elsewhere = self.owner(edge.id)?.is_some_and(|o| o != owner);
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
        match &self.found {
            Some(found) => {
                let mut owners = found.incoming.get(&id).into_iter().flatten();
                held |= owners.any(|owner| !self.rows.contains_key(owner));
            }
            None => self.base.scan_incoming(id, |i| {
                held |= !self.rows.contains_key(&i.owner);
                !held
            })?,
        }
        (!held).then_some(()).ok_or(Error::Missing)
    }
    /// Net changes per map, in [`Map::ALL`] order.
    fn changes(self) -> Result<[Changes<'e>; Map::ALL.len()], Error> {
        let mut out: [Changes<'e>; Map::ALL.len()] = Default::default();
        let [nodes, forward, reverse, edges] = &mut out;
        for (id, body) in self.nodes {
            nodes.insert(node_key(id), body.map(|b| b.as_bytes().into()));
        }
        // Clear every old entry first. A later insertion of the same key wins. A use that
        // is as it was and where it was takes no part in this, so a change in a long row
        // costs no search for each of the others.
        let is_same = |row: &Touched<'_, '_>, slot: usize| {
            let (before, after) = (row.before.get(slot), row.after.get(slot));
            before
                .zip(after)
                .is_some_and(|(before, after)| before.is(after))
        };
        for (&owner, row) in &self.rows {
            for (slot, u) in row.before.iter().enumerate() {
                if is_same(row, slot) {
                    continue;
                }
                forward.insert(slot_key(owner, u.slot), None);
                reverse.insert(use_key(u.target, owner, u.id), None);
                edges.insert(edge_key(u.id), None);
            }
        }
        for (&owner, row) in &self.rows {
            for (slot, edge) in row.after.iter().enumerate() {
                if is_same(row, slot) {
                    continue;
                }
                forward.insert(slot_key(owner, slot), Some(edge.encode()?.into()));
                reverse.insert(
                    use_key(edge.target, owner, edge.id),
                    Some(Cow::Borrowed(&[])),
                );
                edges.insert(edge_key(edge.id), Some(owner.to_le_bytes().to_vec().into()));
            }
        }
        for (map, changes) in Map::ALL.into_iter().zip(&mut out) {
            if self.found.is_some() && matches!(map, Map::Reverse | Map::Edges) {
                continue;
            }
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

#[cfg(all(test, feature = "dense"))]
mod bare_tests {
    use super::*;
    use crate::ordered2::{commit, Store};

    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) % n
        }
    }
    /// Right and wrong edits give the same roots or the same refusal with the indexes and
    /// without them.
    #[test]
    fn the_same_edits_are_right_without_the_indexes() {
        const NODES: u64 = 12;
        let r = &mut Random(7);
        let body = || Body::new("Op", 1, &[]).unwrap();
        let edge = |id, target| EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: body(),
        };
        let (mut right, mut wrong) = (0, 0);
        for _ in 0..40 {
            let mut store = Store::new();
            let mut last = 0;
            let mut first: Vec<_> = (1..=NODES).map(|id| Edit::PutNode(id, body())).collect();
            for owner in 1..=NODES {
                let row = (0..r.below(5)).map(|_| {
                    last += 1;
                    edge(last, 1 + r.below(NODES))
                });
                first.push(Edit::SetRow(owner, row.collect()));
            }
            let mut tip = commit(&store, &[], &first).unwrap();
            for _ in 0..60 {
                let pin = tip.admit(&mut store).unwrap();
                let base = Graph::open(&store, pin).unwrap();
                let edits: Vec<_> = (0..1 + r.below(4))
                    .map(|_| {
                        let (id, target) = (1 + r.below(NODES + 1), 1 + r.below(NODES + 1));
                        // One that is new, or somebody's.
                        let used = 1 + r.below(last + 3);
                        match r.below(7) {
                            0 => Edit::PutNode(id, body()),
                            1 => Edit::RemoveNode(id),
                            2 => Edit::InsertEdge(id, 0, edge(used, target)),
                            3 => Edit::ReplaceEdge(edge(used, target)),
                            4 => Edit::RemoveEdge(used),
                            5 => Edit::SetRow(id, vec![]),
                            _ => Edit::SetRow(id, vec![edge(used, target), edge(last + 9, id)]),
                        }
                    })
                    .collect();
                last += 9;
                let mut stage = Stage::new(&store);
                let with = apply(&mut stage, &base, &edits);
                let bare = apply_bare(&mut Stage::new(&store), &base, &edits);
                let expected = with.map(|roots| [roots[Map::Nodes], roots[Map::Forward]]);
                assert_eq!(bare, expected, "{edits:?}");
                match commit(&store, &[pin], &edits) {
                    Ok(next) => (right, tip) = (right + 1, next),
                    Err(_) => {
                        wrong += 1;
                        tip = commit(&store, &[pin], &[]).unwrap();
                    }
                }
            }
        }
        assert!(right > 300 && wrong > 300, "{right} {wrong}");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ordered2::{
            assemble::Assembler,
            commit::Commit,
            edit,
            segment::Segment,
            store::{Shared, Sink, Store},
            Value, Verify,
        },
        Pin,
    };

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
                port: self.below(3) as u32,
                weight: [1.0, -0.0, 0.0, -2.5][self.below(4) as usize],
                body: Body::new("USES", 1, &[("n", Value::Int(self.below(9) as i64))]).unwrap(),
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
    /// An empty graph in a store of its own, which is what a first commit begins with.
    fn nothing(scratch: &mut Store<'static>) -> Pin {
        let origin = Store::new();
        let mut stage = Stage::new(&origin);
        let roots = Assembler::new().finish(&mut stage).unwrap();
        let none = edit::encode(&[]).unwrap();
        let commit = Commit::seal(stage, &[], &roots, none);
        commit.admit(scratch).unwrap()
    }
    type Made = Result<(Roots, Segment, Vec<Shared>), Error>;
    /// The first graph in both ways: as it is built, and as the changes of an empty one.
    fn both(store: &Store<'_>, empty: &Graph<'_>, edits: &[Edit]) -> [Made; 2] {
        let mut stage = Stage::new(store);
        let first = begin(&mut stage, empty, edits).map(|roots| (roots, stage));
        let mut stage = Stage::new(store);
        let later = apply(&mut stage, empty, edits).map(|roots| {
            // What stays empty is still only in the store of the empty graph.
            for map in Map::ALL {
                if roots[map] == empty.roots()[map] {
                    stage.put(empty.store().get(&roots[map]).unwrap().to_vec());
                }
            }
            (roots, stage)
        });
        [first, later].map(|made| {
            made.map(|(roots, stage)| {
                let (segment, shared) = stage.seal();
                (roots, segment, shared)
            })
        })
    }
    fn assert_same([first, later]: [Made; 2], what: &str) -> Result<(), Error> {
        match (first, later) {
            (Ok(first), Ok(later)) => {
                assert_eq!(first.0, later.0, "{what}");
                assert!(first.1.bytes() == later.1.bytes(), "{what}");
                let pins = |all: &[Shared]| all.iter().map(|s| s.pin).collect::<Vec<_>>();
                assert_eq!(pins(&first.2), pins(&later.2), "{what}");
                Ok(())
            }
            (Err(first), Err(later)) => {
                assert_eq!(first, later, "{what}");
                Err(first)
            }
            (first, later) => panic!("{:?} {:?}: {what}", first.err(), later.err()),
        }
    }
    /// The first graph is built another way than later ones, and has to be the same graph
    /// or the same refusal, made of the same objects. Also if the store has some of them.
    #[test]
    fn a_first_graph_is_what_the_same_edits_make_of_an_empty_one() {
        let mut scratch = Store::new();
        let origin = nothing(&mut scratch);
        let empty = Graph::open(&scratch, origin).unwrap();
        let (mut store, mut random) = (Store::new(), Random(42));
        let (mut good, mut refused) = (0, 0);
        for round in 0..4000 {
            // Now and then a graph of many chunks.
            let ids = match round % 400 {
                0 => 2000,
                _ => 1 + random.below(8),
            };
            let mut edits: Vec<_> = (1..=ids)
                .map(|id| Edit::PutNode(id, Body::new("Op", id, &[]).unwrap()))
                .collect();
            edits.extend((0..random.below(6)).map(|_| random.edit(ids)));
            let what = match ids {
                2000 => format!("round {round}"),
                _ => format!("{edits:?}"),
            };
            let made = both(&store, &empty, &edits);
            if let (Ok((_, segment, _)), 0) = (&made[0], round % 50) {
                let bytes = segment.bytes().to_vec();
                store.attach(bytes, segment.pin(), Verify::Now).unwrap();
            }
            match assert_same(made, &what) {
                Ok(()) => good += 1,
                Err(_) => refused += 1,
            }
        }
        assert!(good > 500 && refused > 500, "{good} {refused}");
    }
    /// A first commit can share its chunks with a store that is damaged. Nothing else
    /// would notice that what it names there cannot be read.
    #[test]
    fn a_first_graph_is_not_built_on_a_damaged_root() {
        let mut scratch = Store::new();
        let origin = nothing(&mut scratch);
        let empty = Graph::open(&scratch, origin).unwrap();
        let node = |id| Edit::PutNode(id, Body::new("Op", id, &[]).unwrap());
        let mut edits: Vec<_> = (1..=5).map(node).collect();
        let whole = both(&Store::new(), &empty, &edits);
        let [Ok((_, segment, _)), _] = &whole else {
            panic!("a good graph")
        };
        // Another graph with the same nodes.
        let row = vec![Random(7).edge(5)];
        edits.push(Edit::SetRow(1, row));
        let (mut damaged, mut good) = (0, 0);
        for at in 0..segment.bytes().len() {
            let mut bytes = segment.bytes().to_vec();
            bytes[at] ^= 1;
            let mut store = Store::new();
            if store.attach(bytes, segment.pin(), Verify::OnRead).is_err() {
                continue;
            }
            match assert_same(both(&store, &empty, &edits), &format!("byte {at}")) {
                Ok(()) => good += 1,
                Err(e) => {
                    assert_eq!(e, Error::Damaged);
                    damaged += 1;
                }
            }
        }
        assert!(damaged > 50 && good > 50, "{damaged} {good}");
    }
}
