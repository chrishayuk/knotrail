//! What an occurrence depends on, what depends on it, and why.
use crate::{checked, Result};
use knotrail::{
    ordered2::{
        analysis::{path, reach as search, Direction},
        Graph, Occurrence, Outgoing,
    },
    Id,
};
use serde_json::{json, Value};

/// A graph, how to present an occurrence of it, and how many uses to read.
pub struct Reach<'g, 'a> {
    pub graph: &'g Graph<'a>,
    pub named: fn(&Occurrence<'_>) -> Value,
    pub limit: u64,
}
impl Reach<'_, '_> {
    fn named(&self, id: Id) -> Result<Value> {
        checked(self.graph.get(id)).map(|node| (self.named)(&node))
    }
    /// All that an occurrence depends on and all that depends on it, however far
    /// away, the nearest first. One that reads itself is not listed for that.
    pub fn around(&self, id: Id) -> Result<Value> {
        let all = |direction| -> Result<Value> {
            let found = checked(search(self.graph, [id], direction, |_| true, self.limit))?;
            let others = found.into_iter().skip(1);
            others.map(|id| self.named(id)).collect()
        };
        let mut found = self.named(id)?;
        found["depends_on"] = all(Direction::Inputs)?;
        found["needed_by"] = all(Direction::Readers)?;
        Ok(found)
    }
    /// The shortest way by which one occurrence depends on another.
    pub fn why(&self, from: Id, to: Id) -> Result<Value> {
        let way = checked(path(self.graph, from, to, |_| true, self.limit))?;
        let one = |edge: &Outgoing<'_>| {
            let mut step = self.named(edge.owner)?;
            step["slot"] = json!(edge.slot);
            step["reads"] = self.named(edge.target)?;
            Ok(step)
        };
        let way = way.map(|way| way.iter().map(one).collect::<Result<Vec<_>>>());
        let mut found = self.named(from)?;
        found["on"] = self.named(to)?;
        found["is_dependent"] = json!(way.is_some());
        found["path"] = json!(way.transpose()?);
        Ok(found)
    }
}
