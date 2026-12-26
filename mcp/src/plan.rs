//! Plans as a model writes them, by name. The engine uses numbers, so each name
//! gets one that it keeps in every later plan.
use knotrail::snapshot::pin;
use knotrail_cli::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// JSON numbers are exact up to here.
const EXACT: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    name: String,
    does: Does,
    /// Only for the operation that counts.
    needed: Option<u64>,
    #[serde(default)]
    reads: Vec<Reads>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Reads {
    Name(String),
    Weighted(Weighted),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Weighted {
    name: String,
    weight: f64,
}
impl Reads {
    fn name(&self) -> &str {
        match self {
            Self::Name(name) | Self::Weighted(Weighted { name, .. }) => name,
        }
    }
}
#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Input,
    Sum,
    Product,
    And,
    Or,
    AtLeast,
    None,
    Fingerprint,
}
impl Does {
    pub const ALL: [Self; 8] = [
        Self::Input,
        Self::Sum,
        Self::Product,
        Self::And,
        Self::Or,
        Self::AtLeast,
        Self::None,
        Self::Fingerprint,
    ];
}
impl Operation {
    /// What a model often gets wrong, in terms that it can act on. The live
    /// graph checks everything again.
    fn check(&self, known: &BTreeMap<&str, &Self>) -> Result<()> {
        let name = &self.name;
        if self.does == Does::Input && !self.reads.is_empty() {
            return Err(format!(
                "{name}: an input reads nothing, so leave out reads"
            ));
        }
        // Anything else would ignore the weight and still give a result.
        let takes_weights = matches!(self.does, Does::Sum | Does::Product);
        let weighted = |read: &&Reads| matches!(read, Reads::Weighted(_));
        if let Some(read) = self.reads.iter().find(weighted).filter(|_| !takes_weights) {
            return Err(format!(
                "{name}: only sum and product take a weight, so read {} by its name alone",
                read.name()
            ));
        }
        let mut targets = self.reads.iter().map(Reads::name);
        match targets.find(|target| !known.contains_key(target)) {
            Some(target) => Err(format!(
                "{name} reads {target}, which is not among the operations"
            )),
            None => Ok(()),
        }
    }
    fn does(&self) -> Result<Value> {
        let counted = |needed: usize| json!({ "at_least": {"needed": needed} });
        match (self.does, self.needed) {
            (Does::And | Does::Or, None) if self.reads.is_empty() => {
                Err(format!("{}: and, or read something", self.name))
            }
            (Does::And, None) => Ok(counted(self.reads.len())),
            (Does::Or, None) => Ok(counted(1)),
            (Does::AtLeast, Some(needed)) => Ok(json!({ "at_least": {"needed": needed} })),
            (Does::AtLeast, None) => Err(format!("{}: at_least takes needed", self.name)),
            (_, Some(_)) => Err(format!("{}: only at_least takes needed", self.name)),
            (does, None) => Ok(json!(does)),
        }
    }
}
fn number(name: &str) -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = pin(name.as_bytes());
    (u64::from_le_bytes([a, b, c, d, e, f, g, h]) & EXACT).max(1)
}
/// Names that read each other in a circle, beginning and ending with the same.
/// Looks at each read once, because the plan can be of any size here.
fn circle<'a>(known: &BTreeMap<&'a str, &'a Operation>) -> Option<Vec<&'a str>> {
    let mut done = BTreeSet::new();
    for start in known.keys() {
        // The way to where we are, and how many reads were followed from each.
        let mut path = vec![(*start, 0)];
        let mut open = BTreeSet::from([*start]);
        while let Some((name, followed)) = path.last_mut() {
            let (name, read) = (*name, known[*name].reads.get(*followed));
            *followed += 1;
            let Some(target) = read.map(Reads::name) else {
                open.remove(name);
                done.insert(name);
                path.pop();
                continue;
            };
            if open.contains(target) {
                let names = path.iter().map(|(name, _)| *name);
                let circle = names.skip_while(|name| *name != target);
                return Some(circle.chain([target]).collect());
            }
            if !done.contains(target) {
                open.insert(target);
                path.push((target, 0));
            }
        }
    }
    None
}
/// The plan in the form that live graphs take, which checks it.
pub fn numbered(operations: &[Operation]) -> Result<Vec<u8>> {
    let reads = |read: &Reads| match read {
        Reads::Name(name) => json!({"from": number(name)}),
        Reads::Weighted(Weighted { name, weight }) => {
            json!({"from": number(name), "weight": weight})
        }
    };
    let known: BTreeMap<&str, &Operation> =
        operations.iter().map(|o| (o.name.as_str(), o)).collect();
    for operation in operations {
        operation.check(&known)?;
    }
    if let Some(circle) = circle(&known) {
        let circle = circle.join(" reads ");
        return Err(format!("nothing may depend on itself, but {circle}"));
    }
    let one = |operation: &Operation| {
        Ok(json!({
            "id": number(&operation.name),
            "name": operation.name,
            "does": operation.does()?,
            "reads": operation.reads.iter().map(reads).collect::<Vec<_>>(),
        }))
    };
    let all: Vec<Value> = operations.iter().map(one).collect::<Result<_>>()?;
    Ok(json!({ "operations": all }).to_string().into_bytes())
}
/// Names for the numbers in a report.
pub struct Names(BTreeMap<String, String>);
impl Names {
    /// From any report that lists operations.
    pub fn of(status: &Value) -> Self {
        let operations = status["operations"].as_array().into_iter().flatten();
        let text = |value: &Value| value.as_str().map(str::to_string);
        let one = |o: &Value| Some((text(&o["id"])?, text(&o["name"])?));
        Self(operations.filter_map(one).collect())
    }
    pub fn learn(&mut self, operations: &[Operation]) {
        let names = operations.iter().map(|o| &o.name);
        self.0
            .extend(names.map(|name| (number(name).to_string(), name.clone())));
    }
    /// The same report without a number for any operation.
    pub fn put(&self, report: Value) -> Value {
        match report {
            Value::Array(items) => items.into_iter().map(|item| self.put(item)).collect(),
            Value::Object(fields) => Value::Object(self.fields(fields)),
            Value::String(text) => Value::String(self.0.get(&text).cloned().unwrap_or(text)),
            other => other,
        }
    }
    fn fields(&self, mut fields: Map<String, Value>) -> Map<String, Value> {
        if let Some(id) = fields.remove("id") {
            fields.entry("name").or_insert(id);
        }
        let each = fields.into_iter();
        each.map(|(key, value)| (key, self.put(value))).collect()
    }
}
