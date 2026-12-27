//! The plan on an `ordered1` snapshot.
use super::{Output, Query};
use crate::{
    snapshot::{Node, Snapshot, Use},
    Error, Id, Pin,
};

/// Read-only projection. Counts are for inspection, never execution support.
#[derive(Debug, PartialEq, Eq)]
pub enum Projection<'a> {
    /// One declaration per matched path.
    Nodes(Vec<Node<'a>>),
    /// One logical ID per matched path.
    Ids(Vec<Id>),
    /// Total matching paths including parallel occurrences.
    Count(usize),
}
/// A projection tied to the revision from which it was computed.
#[derive(Debug, PartialEq, Eq)]
pub struct Report<'a> {
    /// Authority for the returned local identities.
    pub root: Pin,
    /// Start probes plus inspected directed slots, including misses.
    pub visits: usize,
    /// Only returned after complete execution.
    pub result: Projection<'a>,
}
struct Search<'q, 'a> {
    q: &'q Query,
    view: Snapshot<'a>,
    left: usize,
    path: Vec<(Id, usize)>,
    result: Projection<'a>,
}
impl<'a> Search<'_, 'a> {
    fn debit(&mut self) -> Result<(), Error> {
        self.left = self.left.checked_sub(1).ok_or(Error::Limit)?;
        Ok(())
    }
    fn follow(&mut self, id: Id) -> Result<(), Error> {
        let v = self.view;
        if self.q.reverse {
            for u in v.incoming(id)? {
                self.consider(u, u.source)?;
            }
        } else {
            for u in v.row(id)?.uses() {
                self.consider(u, u.edge.target)?;
            }
        }
        Ok(())
    }
    fn consider(&mut self, u: Use<'a>, id: Id) -> Result<(), Error> {
        self.debit()?;
        let identity = (u.source, u.slot);
        if u.edge.role != self.q.role || self.path.contains(&identity) {
            return Ok(());
        }
        self.path.push(identity);
        if self.path.len() >= self.q.min as usize {
            let node = self.view.get(id)?;
            if self.q.to.accepts(node.id, node.label) {
                match &mut self.result {
                    Projection::Nodes(rows) => rows.push(node),
                    Projection::Ids(rows) => rows.push(id),
                    Projection::Count(n) => *n += 1,
                }
            }
        }
        if self.path.len() < self.q.max as usize {
            self.follow(id)?;
        }
        self.path.pop();
        Ok(())
    }
}
impl Query {
    /// Bounded inspection with directed relationship uniqueness per path.
    /// A start ID uses binary lookup. Otherwise inspect all starts in ID order.
    /// The logical visit cap excludes index comparisons, admission and output
    /// encoding. At most one output per charged slot can be retained.
    pub fn inspect<'a>(&self, view: Snapshot<'a>, budget: usize) -> Result<Report<'a>, Error> {
        self.check()?;
        let result = match self.output {
            Output::Count => Projection::Count(0),
            Output::Id => Projection::Ids(vec![]),
            Output::Node => Projection::Nodes(vec![]),
        };
        let mut s = Search {
            q: self,
            view,
            left: budget,
            path: Vec::with_capacity(self.max as usize),
            result,
        };
        if let Some(id) = self.from.id {
            s.debit()?;
            match view.get(id) {
                Ok(n) if self.from.accepts(n.id, n.label) => s.follow(id)?,
                Ok(_) | Err(Error::Missing) => (),
                Err(e) => return Err(e),
            }
        } else {
            for n in view.nodes() {
                s.debit()?;
                if self.from.accepts(n.id, n.label) {
                    s.follow(n.id)?;
                }
            }
        }
        Ok(Report {
            root: view.root(),
            visits: budget - s.left,
            result: s.result,
        })
    }
}
