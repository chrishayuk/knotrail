//! Plans as a model writes them, by name. The engine uses numbers, so each name
//! gets one that it keeps in every later plan.
use knotrail::snapshot::pin;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// JSON numbers are exact up to here.
const EXACT: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    name: String,
    does: Does,
    #[serde(default)]
    reads: Vec<Reads>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Reads {
    Name(String),
    Weighted { name: String, weight: f64 },
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Does {
    Input,
    Sum,
    Product,
    AtLeast { needed: u64 },
    None,
    Fingerprint,
}
impl Does {
    fn plan(self) -> Value {
        match self {
            Self::Input => json!("input"),
            Self::Sum => json!("sum"),
            Self::Product => json!("product"),
            Self::None => json!("none"),
            Self::Fingerprint => json!("fingerprint"),
            Self::AtLeast { needed } => json!({"at_least": {"needed": needed}}),
        }
    }
}
fn number(name: &str) -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = pin(name.as_bytes());
    (u64::from_le_bytes([a, b, c, d, e, f, g, h]) & EXACT).max(1)
}
/// The plan in the form that live graphs take, which checks it.
pub fn numbered(operations: &[Operation]) -> Vec<u8> {
    let reads = |read: &Reads| match read {
        Reads::Name(name) => json!({"from": number(name)}),
        Reads::Weighted { name, weight } => json!({"from": number(name), "weight": weight}),
    };
    let one = |operation: &Operation| {
        json!({
            "id": number(&operation.name),
            "name": operation.name,
            "does": operation.does.plan(),
            "reads": operation.reads.iter().map(reads).collect::<Vec<_>>(),
        })
    };
    let all: Vec<Value> = operations.iter().map(one).collect();
    json!({ "operations": all }).to_string().into_bytes()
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
