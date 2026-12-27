//! What an operation depends on, what depends on it, and why.
use super::{formula::name, plan::MOST_USES, view::View};
use crate::{reach::Reach, Result};
use knotrail::ordered2::{Graph, Occurrence};
use serde_json::{json, Value};

fn named(node: &Occurrence<'_>) -> Value {
    json!({"id": node.id.to_string(), "name": name(node)})
}
const fn within<'g, 'a>(graph: &'g Graph<'a>) -> Reach<'g, 'a> {
    Reach {
        graph,
        named,
        limit: MOST_USES,
    }
}
impl View<'_> {
    pub fn reach(self, text: &str) -> Result<Value> {
        within(&self.tip()?).around(self.find(text)?.id)
    }
    pub fn why(self, reader: &str, input: &str) -> Result<Value> {
        within(&self.tip()?).why(self.find(reader)?.id, self.find(input)?.id)
    }
}
