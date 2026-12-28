//! What another plan would change, on the same observations.
use super::{formula::name, store::Live};
use crate::{checked, Result};
use knotrail::{compute::Status, Id};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Every result of a live graph. Waiting is a result too.
pub struct Results {
    ticks: u64,
    /// Names, declarations and rows before the first tick.
    declared: BTreeMap<Id, (String, String)>,
    /// None while it waits. Missing where it does not exist.
    seen: BTreeMap<(Id, u64), Option<f64>>,
}
impl Results {
    pub fn of(live: &Live) -> Result<Self> {
        let session = live.evolution().session();
        let first = live.first()?;
        let mut declared = BTreeMap::new();
        for node in checked(first.nodes())? {
            let row = checked(first.row(node.id))?;
            let uses: Vec<_> = row.uses().iter().map(|u| u.declaration()).collect();
            let says = format!("{:?} {uses:?}", node.record);
            declared.insert(node.id, (name(&node).to_string(), says));
        }
        let mut seen = BTreeMap::new();
        for id in declared.keys() {
            for tick in 0..session.ticks() {
                if let Some(status) = session.status(tick, *id) {
                    let value = match status {
                        Status::Value(value) => Some(*value),
                        Status::Pending(_) => None,
                        Status::Lost => checked(Err(knotrail::Error::Missing))?,
                    };
                    seen.insert((*id, tick), value);
                }
            }
        }
        Ok(Self {
            ticks: session.ticks(),
            declared,
            seen,
        })
    }
    /// The first tick at which an operation of both plans differs, to the bit.
    fn difference(&self, other: &Self, id: Id) -> Option<Value> {
        let at = |side: &Self, tick| side.seen.get(&(id, tick)).copied().flatten();
        let bits = |value: Option<f64>| value.map(f64::to_bits);
        let differs = |tick: &u64| bits(at(self, *tick)) != bits(at(other, *tick));
        let tick = (0..self.ticks).find(differs)?;
        Some(json!({"tick": tick, "before": at(self, tick), "after": at(other, tick)}))
    }
    /// Operations that the plans declare differently are listed apart from
    /// those that only notice.
    pub fn compare(&self, other: &Self) -> Value {
        let (mut replaced, mut noticed) = (vec![], vec![]);
        for (id, (name, says)) in &self.declared {
            let mut entry = json!({"id": id.to_string(), "name": name});
            let is_kept = other.declared.get(id).is_some_and(|(_, now)| now == says);
            let difference = self.difference(other, *id);
            if !other.declared.contains_key(id) {
                entry["is_gone"] = json!(true);
            } else if let Some(difference) = &difference {
                entry["first_difference"] = difference.clone();
            }
            match is_kept {
                false => replaced.push(entry),
                true if difference.is_some() => noticed.push(entry),
                true => {}
            }
        }
        let new = other.declared.iter();
        let new = new.filter(|(id, _)| !self.declared.contains_key(id));
        let new = new.map(|(id, (name, _))| json!({"id": id.to_string(), "name": name}));
        json!({
            "ticks": self.ticks,
            // With no tick there is nothing to go by.
            "is_noticed": (self.ticks > 0).then_some(!noticed.is_empty()),
            "replaced": replaced,
            "new": new.collect::<Vec<_>>(),
            "noticed": noticed,
        })
    }
}
