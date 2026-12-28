//! What a live graph says at the moment, for good or while something is tried.
use super::formula::{is_input, name, Formulas, Role};
use crate::{checked, hex, Result};
use knotrail::{
    compute::{Session, Status},
    ordered2::{Graph, Occurrence, Store},
    Id,
};
use serde_json::{json, Value};

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub session: &'a Session<Formulas>,
    pub store: &'a Store<'static>,
}
impl<'a> View<'a> {
    pub fn tip(self) -> Result<Graph<'a>> {
        checked(Graph::open(self.store, self.session.revision()))
    }
    /// Find an operation by its ID or its name.
    pub fn find(self, text: &str) -> Result<Occurrence<'a>> {
        let nodes = checked(self.tip()?.nodes())?;
        let id = text.parse::<Id>().ok();
        let is_meant = |node: &Occurrence<'_>| match id {
            Some(id) => node.id == id,
            None => name(node) == text,
        };
        let found = nodes.into_iter().find(is_meant);
        found.ok_or_else(|| format!("there is no operation {text}"))
    }
    pub fn expect_tick(self, tick: u64) -> Result<()> {
        let ticks = self.session.ticks();
        match tick < ticks {
            true => Ok(()),
            false => Err(format!("there are only {ticks} ticks")),
        }
    }
    /// Every operation at a tick, or at the last one: what it reads there, and
    /// either its value or where its waiting starts.
    pub fn status(self, tick: Option<u64>) -> Result<Value> {
        let session = self.session;
        let tick = tick.or(session.ticks().checked_sub(1));
        tick.map_or(Ok(()), |tick| self.expect_tick(tick))?;
        let tip = self.tip()?;
        let revision = tick.and_then(|tick| session.revision_at(tick));
        let revision = revision.unwrap_or(session.revision());
        let graph = checked(Graph::open(self.store, revision))?;
        let mut operations = vec![];
        for node in checked(graph.nodes())? {
            let row = checked(graph.row(node.id))?;
            let today = row.uses().iter();
            let today = today.filter(|edge| Role::of(edge) != Some(Role::Yesterday));
            let reads: Vec<_> = today.map(|edge| edge.target.to_string()).collect();
            let mut entry = json!({"id": node.id.to_string(), "name": name(&node), "reads": reads});
            if is_input(&node) {
                entry["is_input"] = json!(true);
            }
            match tick.and_then(|tick| Some((tick, session.status(tick, node.id)?))) {
                Some((_, Status::Value(value))) => entry["value"] = json!(value),
                Some((tick, Status::Pending(_))) => {
                    let mut waits = vec![];
                    for (tick, id) in checked(session.blockers(&tip, tick, node.id))? {
                        let name = name(&checked(graph.get(id))?);
                        waits.push(json!({"tick": tick, "id": id.to_string(), "name": name}));
                    }
                    entry["waits_for"] = json!(waits);
                }
                Some((_, Status::Lost)) => checked(Err(knotrail::Error::Missing))?,
                None => {}
            }
            operations.push(entry);
        }
        Ok(json!({
            "tick": tick,
            "ticks": session.ticks(),
            "commit": hex(revision),
            "operations": operations,
        }))
    }
}
