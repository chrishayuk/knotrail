//! What an operation depends on, what depends on it, and why.
use super::{formula::name, plan::MOST_USES, view::View};
use crate::{checked, Result};
use knotrail::{
    ordered2::analysis::{path, reach, Direction},
    Id,
};
use serde_json::{json, Value};

impl View<'_> {
    fn named(self, id: Id) -> Result<Value> {
        let node = checked(self.tip()?.get(id))?;
        Ok(json!({"id": id.to_string(), "name": name(&node)}))
    }
    /// All that an operation depends on and all that depends on it, however far
    /// away, the nearest first. An operation that remembers its last value is
    /// not listed for that.
    pub fn reach(self, text: &str) -> Result<Value> {
        let (graph, id) = (self.tip()?, self.find(text)?.id);
        let all = |direction| -> Result<Value> {
            let found = checked(reach(&graph, [id], direction, |_| true, MOST_USES))?;
            let others = found.into_iter().skip(1);
            others.map(|id| self.named(id)).collect()
        };
        let mut found = self.named(id)?;
        found["depends_on"] = all(Direction::Inputs)?;
        found["needed_by"] = all(Direction::Readers)?;
        Ok(found)
    }
    /// The shortest way by which one operation depends on another.
    pub fn why(self, reader: &str, input: &str) -> Result<Value> {
        let (graph, from, to) = (self.tip()?, self.find(reader)?.id, self.find(input)?.id);
        let way = checked(path(&graph, from, to, |_| true, MOST_USES))?;
        let one = |edge: &knotrail::ordered2::Outgoing<'_>| {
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
