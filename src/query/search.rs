//! The plan on one commit of an `ordered2` graph.
use super::{Output, Query};
use crate::{
    ordered2::{
        node_key, slot_key, use_key, Graph, Incoming, Lookups, Map, Maps, Occurrence, Outgoing,
        START,
    },
    Error, Id, Pin,
};
use std::collections::HashMap;

/// Towards the readers, rows with more uses than this are kept once read. A
/// shorter one costs less to read again than to keep.
const LONG: usize = 16;

/// What a query found, in the order in which it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found<'a> {
    /// One occurrence for each path, with its properties.
    Nodes(Vec<Occurrence<'a>>),
    /// One ID for each path.
    Ids(Vec<Id>),
    /// How many paths there are. Parallel uses make paths of their own.
    Count(usize),
}
/// The complete answer to a query about one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<'a> {
    /// The commit that was asked. IDs in the answer mean nothing without it.
    pub commit: Pin,
    /// Starts that were probed and uses that were inspected, misses included.
    pub visits: usize,
    /// Uses that were read from rows, which the visits do not bound. Forwards
    /// each is a visit too. Backwards the whole row of every owner is read, so
    /// one visit can stand for as many as the longest row has.
    pub reads: usize,
    /// All that matches.
    pub found: Found<'a>,
}
impl Query {
    /// Everything that this plan matches in a graph, within a number of visits.
    ///
    /// Paths are followed depth first, and there is one result for each. No path
    /// takes the same use twice, but it may meet an occurrence again. Starts
    /// come in ID order. Outgoing uses come in slot order, and incoming ones by
    /// owner and then by slot.
    ///
    /// Each start that is probed is one visit, also if there is none with that
    /// ID, and so is each use that is inspected, whatever its role. With fewer
    /// visits than that this refuses with [`Error::Limit`], and a graph that
    /// cannot be read is refused too. There is never a partial answer.
    ///
    /// Following uses backwards also reads the row of every owner, because only
    /// that has the slots. This is not charged, so the limit does not bound it.
    /// [`Answer::reads`] tells how many uses were read, but a refusal does not.
    /// A row of more than 16 uses is read once and kept until the answer is
    /// there, with 24 bytes for each use. So there are never more reads than 16
    /// for each visit and once all uses in the longer rows.
    ///
    /// ```
    /// use knotrail::{cypher, ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store}, Found};
    ///
    /// // A town is fed twice by the same plant.
    /// let (plant, town) = (1, 2);
    /// let line = |id| {
    ///     let body = Body::new("FEEDS", 1, &[])?;
    ///     Ok::<_, knotrail::Error>(EdgeDecl { id, target: town, port: 0, weight: 1.0, body })
    /// };
    /// let edits = [
    ///     Edit::PutNode(plant, Body::new("Plant", 1, &[])?),
    ///     Edit::PutNode(town, Body::new("Town", 1, &[])?),
    ///     Edit::SetRow(plant, vec![line(10)?, line(20)?]),
    /// ];
    /// let mut store = Store::new();
    /// let tip = commit(&store, &[], &edits)?.admit(&mut store)?;
    /// let graph = Graph::open(&store, tip)?;
    ///
    /// let query = cypher::parse("MATCH (a:Town)<-[:FEEDS]-(b) RETURN b.id")?;
    /// // Two starts, of which one is a town, and two uses.
    /// let answer = query.run(&graph, 4)?;
    /// assert_eq!((answer.visits, answer.found), (4, Found::Ids(vec![plant, plant])));
    /// assert!(query.run(&graph, 3).is_err());
    /// # Ok::<(), knotrail::Error>(())
    /// ```
    pub fn run<'a>(&self, graph: &Graph<'a>, visits: usize) -> Result<Answer<'a>, Error> {
        self.check()?;
        let mut search = Search::new(self, graph, visits);
        match self.from.id {
            Some(id) => {
                search.charge()?;
                let key = node_key(id);
                // Not `node`, whose error is the same for a chunk that is lost.
                if let Some(bytes) = search.lookups.find(Map::Nodes, &key)? {
                    search.start(Occurrence::decode(key, bytes)?)?;
                }
            }
            None => graph.scan(Map::Nodes, &START, |key, bytes| {
                search.charge()?;
                search.start(Occurrence::decode(key, bytes)?)?;
                Ok(true)
            })?,
        }
        Ok(Answer {
            commit: graph.commit(),
            visits: visits - search.left,
            reads: search.reads,
            found: search.found,
        })
    }
}
/// A use on the way from one occurrence to the next.
#[derive(Clone, Copy)]
struct Step {
    edge: Id,
    next: Id,
    /// Whether it has the role that the plan asks for.
    fits: bool,
}
struct Search<'q, 'a> {
    query: &'q Query,
    lookups: Lookups<'a>,
    left: usize,
    reads: usize,
    /// The uses that led here.
    path: Vec<Id>,
    /// Rows with many uses that were read, sorted by target and then by slot.
    long: HashMap<Id, Vec<Step>>,
    found: Found<'a>,
}
impl<'q, 'a> Search<'q, 'a> {
    fn new(query: &'q Query, graph: &Graph<'a>, visits: usize) -> Self {
        Self {
            query,
            lookups: Lookups::new(*graph),
            left: visits,
            reads: 0,
            path: Vec::with_capacity(query.max.into()),
            long: HashMap::new(),
            found: match query.output {
                Output::Node => Found::Nodes(vec![]),
                Output::Id => Found::Ids(vec![]),
                Output::Count => Found::Count(0),
            },
        }
    }
    fn charge(&mut self) -> Result<(), Error> {
        self.left = self.left.checked_sub(1).ok_or(Error::Limit)?;
        Ok(())
    }
    fn start(&mut self, node: Occurrence<'a>) -> Result<(), Error> {
        match self.query.from.accepts(node.id, node.record.label) {
            true => self.follow(node.id),
            false => Ok(()),
        }
    }
    /// At most as deep as the plan has hops.
    fn follow(&mut self, id: Id) -> Result<(), Error> {
        let steps = match self.query.reverse {
            true => self.readers(id)?,
            false => self.inputs(id)?,
        };
        for step in steps {
            self.charge()?;
            if step.fits && !self.path.contains(&step.edge) {
                self.path.push(step.edge);
                self.arrive(step.next)?;
                self.path.pop();
            }
        }
        Ok(())
    }
    fn arrive(&mut self, id: Id) -> Result<(), Error> {
        if self.path.len() >= self.query.min.into() {
            let node = self.lookups.node(id)?;
            if self.query.to.accepts(id, node.record.label) {
                match &mut self.found {
                    Found::Nodes(nodes) => nodes.push(node),
                    Found::Ids(ids) => ids.push(id),
                    Found::Count(count) => *count += 1,
                }
            }
        }
        match self.path.len() < self.query.max.into() {
            true => self.follow(id),
            false => Ok(()),
        }
    }
    /// Only an empty row leaves open whether there is such an occurrence.
    fn expect(&self, id: Id) -> Result<(), Error> {
        let is_known = self.lookups.has_node(id)?;
        is_known.then_some(()).ok_or(Error::Missing)
    }
    fn step(&self, edge: &Outgoing<'_>) -> Step {
        Step {
            edge: edge.id,
            next: edge.target,
            fits: edge.record.label == self.query.role,
        }
    }
    /// The row of an occurrence. All of it will be charged, so one that is
    /// longer than what is left is refused without reading on.
    fn inputs(&mut self, id: Id) -> Result<Vec<Step>, Error> {
        let mut steps = vec![];
        let each = |key: [u64; 3], bytes| {
            if key[0] != id {
                return Ok(false);
            }
            if steps.len() == self.left {
                return Err(Error::Limit);
            }
            if key != slot_key(id, steps.len()) {
                return Err(Error::Invalid);
            }
            steps.push(self.step(&Outgoing::decode(key, bytes)?));
            Ok(true)
        };
        self.lookups.walk(Map::Forward, &slot_key(id, 0), each)?;
        if steps.is_empty() {
            self.expect(id)?;
        }
        self.reads += steps.len();
        Ok(steps)
    }
    /// The uses that lead to an occurrence, by owner and then by slot. They are
    /// stored by owner and edge ID. Bounded like [`Search::inputs`].
    fn readers(&mut self, id: Id) -> Result<Vec<Step>, Error> {
        let (mut incoming, left) = (vec![], self.left);
        let each = |[target, owner, edge]: [u64; 3], _: &[u8]| {
            if target != id {
                return Ok(false);
            }
            if incoming.len() == left {
                return Err(Error::Limit);
            }
            incoming.push(Incoming { owner, edge });
            Ok(true)
        };
        self.lookups.walk(Map::Reverse, &use_key(id, 0, 0), each)?;
        if incoming.is_empty() {
            self.expect(id)?;
        }
        let mut steps = Vec::with_capacity(incoming.len());
        for stored in incoming.chunk_by(|a, b| a.owner == b.owner) {
            let start = steps.len();
            self.add_uses(stored[0].owner, id, &mut steps)?;
            let is_stored = |step: &Step| stored.binary_search_by_key(&step.edge, |i| i.edge);
            let uses = &steps[start..];
            // The index is derived from the rows, so both must say the same.
            if uses.len() != stored.len() || uses.iter().any(|step| is_stored(step).is_err()) {
                return Err(Error::Invalid);
            }
        }
        Ok(steps)
    }
    /// Add the uses that an owner has of one target, in slot order.
    fn add_uses(&mut self, owner: Id, target: Id, steps: &mut Vec<Step>) -> Result<(), Error> {
        let back = |step: &Step| Step {
            next: owner,
            ..*step
        };
        if !self.long.contains_key(&owner) {
            let row = self.lookups.uses_of(owner)?;
            self.reads += row.len();
            let mut row: Vec<_> = row.iter().map(|edge| self.step(edge)).collect();
            if row.len() <= LONG {
                steps.extend(row.iter().filter(|step| step.next == target).map(back));
                return Ok(());
            }
            // A stable sort, so slots stay in order.
            row.sort_by_key(|step| step.next);
            self.long.insert(owner, row);
        }
        let row = &self.long[&owner];
        let row = &row[row.partition_point(|step| step.next < target)..];
        steps.extend(row.iter().take_while(|step| step.next == target).map(back));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{commit, Body, EdgeDecl, Edit, Store};

    /// The answer names no uses, and equal uses of one owner lead to equal paths.
    /// So this looks at the uses themselves. Their IDs run against the slots, in
    /// rows on both sides of the length from which they are kept.
    #[test]
    fn readers_come_by_owner_and_then_by_slot() {
        const TARGETS: usize = 3;
        let body = |label| Body::new(label, 1, &[]).unwrap();
        let widths = [1, 5, LONG, LONG + 1, 4 * LONG];
        let ids = 1..=widths.len() as Id;
        let mut edits: Vec<_> = ids.map(|id| Edit::PutNode(id, body("Op"))).collect();
        let mut edge = 1_000;
        for (owner, width) in (1..).zip(widths) {
            let row = (0..width).map(|slot| {
                edge -= 1;
                EdgeDecl {
                    id: edge,
                    target: 1 + (slot % TARGETS) as Id,
                    port: 0,
                    weight: 1.0,
                    body: body(["FEEDS", "SPARE"][slot / TARGETS % 2]),
                }
            });
            edits.push(Edit::SetRow(owner, row.collect()));
        }
        let mut store = Store::new();
        let first = commit(&store, &[], &edits).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let query = crate::cypher::parse("MATCH (a)<-[:FEEDS]-(b) RETURN b").unwrap();
        let mut search = Search::new(&query, &graph, usize::MAX);
        for target in 1..=TARGETS as Id {
            let mut expected = vec![];
            for owner in graph.nodes().unwrap() {
                let row = graph.row(owner.id).unwrap();
                let uses = row.uses().iter().filter(|edge| edge.target == target);
                expected.extend(uses.map(|edge| (edge.id, owner.id, edge.record.label == "FEEDS")));
            }
            // Twice, because the second time the long rows are there.
            for _ in 0..2 {
                let steps = search.readers(target).unwrap();
                let steps = steps.iter().map(|step| (step.edge, step.next, step.fits));
                assert!(steps.eq(expected.iter().copied()));
            }
        }
        assert_eq!(search.long.len(), 2);
        // Six times both short rows with every target, twice the one with a
        // single use, and once each of the long ones.
        assert_eq!(search.reads, 6 * (5 + LONG) + 2 + (LONG + 1) + 4 * LONG);
    }
}
