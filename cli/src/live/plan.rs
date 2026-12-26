//! A live graph as its author writes it.
use super::formula::{reads, unweighted, Does, Role};
use crate::{checked, Result};
use knotrail::{
    ordered2::Edit,
    snapshot::{pin, Id},
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const MAX_OPERATIONS: usize = 4096;
const MAX_READS: usize = 1 << 16;
/// Joins a name and a value on the command line.
pub const ASSIGN: char = '=';

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    operations: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    id: Id,
    name: String,
    does: Does,
    #[serde(default)]
    reads: Vec<Reads>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reads {
    from: Id,
    #[serde(default = "unweighted")]
    weight: f64,
}
/// Why an operation has a connection.
enum Use {
    Reads,
    Yesterday,
    /// One that it adds to another operation later.
    Adds,
}
/// Name a connection after what it is, so that a change elsewhere in the plan
/// leaves it alone. A clash is next to impossible, and the graph refuses it.
fn connection(owner: Id, why: Use, target: Id, repeat: u64) -> Id {
    let parts = [owner, why as u64, target, repeat].map(u64::to_le_bytes);
    let [a, b, c, d, e, f, g, h, ..] = pin(parts.as_flattened());
    Id::from_le_bytes([a, b, c, d, e, f, g, h]).max(1)
}
/// Check a plan and express it as edits to an empty graph.
pub fn edits(json: &[u8]) -> Result<Vec<Edit>> {
    let plan: Plan = serde_json::from_slice(json).map_err(|e| format!("plan: {e}"))?;
    plan.check()?;
    let mut edits = vec![];
    for operation in &plan.operations {
        let mut row = vec![];
        let mut repeats: BTreeMap<Id, u64> = BTreeMap::new();
        for read in &operation.reads {
            let role = operation.does.role();
            let repeat = repeats.entry(read.from).or_default();
            let id = connection(operation.id, Use::Reads, read.from, *repeat);
            *repeat += 1;
            row.push(checked(reads(id, read.from, read.weight, role))?);
        }
        if operation.does.remembers() {
            let id = connection(operation.id, Use::Yesterday, operation.id, 0);
            let yesterday = reads(id, operation.id, unweighted(), Role::Yesterday);
            row.push(checked(yesterday)?);
        }
        let added = connection(operation.id, Use::Adds, operation.id, 0);
        let body = checked(operation.does.body(&operation.name, added))?;
        edits.extend([
            Edit::PutNode(operation.id, body),
            Edit::SetRow(operation.id, row),
        ]);
    }
    Ok(edits)
}
impl Plan {
    fn check(&self) -> Result<()> {
        let all = &self.operations;
        let uses: usize = all.iter().map(|o| o.reads.len()).sum();
        if all.is_empty() || all.len() > MAX_OPERATIONS || uses > MAX_READS {
            let bounds = format!("1..{MAX_OPERATIONS} operations and {MAX_READS} reads");
            return Err(format!("plan: expected {bounds}"));
        }
        let ids: BTreeSet<_> = all.iter().map(|o| o.id).collect();
        let names: BTreeSet<_> = all.iter().map(|o| o.name.as_str()).collect();
        if ids.len() != all.len() || names.len() != all.len() || ids.contains(&0) {
            return Err("plan: IDs and names must be unique, and no ID is zero".into());
        }
        for operation in all {
            operation
                .check(&ids)
                .map_err(|e| format!("plan: {}: {e}", operation.name))?;
        }
        self.connections()?;
        self.order()
    }
    /// Only an operation that takes any number of values can get another one.
    fn connections(&self) -> Result<()> {
        let grows = |o: &&Operation| matches!(o.does, Does::Sum | Does::Product);
        let growing: BTreeSet<_> = self.operations.iter().filter(grows).map(|o| o.id).collect();
        let is_wrong = |o: &&Operation| match o.does {
            Does::Connect { to, .. } => !growing.contains(&to),
            _ => false,
        };
        match self.operations.iter().find(is_wrong) {
            Some(wrong) => Err(format!(
                "plan: {}: to must be a sum or a product",
                wrong.name
            )),
            None => Ok(()),
        }
    }
    /// Refuse a graph that could ever wait for itself, connections included.
    fn order(&self) -> Result<()> {
        let mut needs: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
        for operation in &self.operations {
            let from = operation.reads.iter().map(|read| read.from);
            needs.entry(operation.id).or_default().extend(from);
            if let Does::Connect { from, to, .. } = operation.does {
                needs.entry(to).or_default().insert(from);
            }
        }
        // Each operation is taken once all that it needs are, and each need is
        // looked at once, so a long chain costs no more than a wide plan.
        let mut needed_by: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        let mut open: BTreeMap<Id, usize> = BTreeMap::new();
        for (id, from) in &needs {
            open.insert(*id, from.len());
            for from in from {
                needed_by.entry(*from).or_default().push(*id);
            }
        }
        let is_ready = |(id, open): (&Id, &usize)| (*open == 0).then_some(*id);
        let mut ready: Vec<Id> = open.iter().filter_map(is_ready).collect();
        while let Some(done) = ready.pop() {
            open.remove(&done);
            for id in needed_by.get(&done).into_iter().flatten() {
                let left = open.get_mut(id).expect("it still needed this one");
                *left -= 1;
                if *left == 0 {
                    ready.push(*id);
                }
            }
        }
        if !open.is_empty() {
            let left: Vec<_> = open.keys().map(Id::to_string).collect();
            return Err(format!("plan: a cycle runs through {}", left.join(", ")));
        }
        Ok(())
    }
}
impl Operation {
    fn check(&self, ids: &BTreeSet<Id>) -> Result<()> {
        let is_number = self.name.parse::<Id>().is_ok();
        if self.name.is_empty() || is_number || self.name.contains(ASSIGN) {
            return Err(format!("a name needs a letter and no {ASSIGN:?}"));
        }
        let is_missing = |id: &Id| !ids.contains(id);
        if self.reads.iter().any(|read| is_missing(&read.from)) {
            return Err("it reads an operation that does not exist".into());
        }
        match self.does {
            Does::Input if !self.reads.is_empty() => Err("an input reads nothing".into()),
            Does::AtLeast { needed } if needed == 0 || needed > self.reads.len() as u64 => {
                Err("needed must be between one and the number of reads".into())
            }
            Does::Connect { from, .. } if is_missing(&from) => {
                Err("it connects an operation that does not exist".into())
            }
            _ => Ok(()),
        }
    }
}
