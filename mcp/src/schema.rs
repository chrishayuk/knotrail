//! The parts of what tools declare that they take.
use crate::{
    arguments::{Kind, MOST_CHANGES},
    plan::Does,
};
use serde_json::{json, Value};

pub fn text(about: &str) -> Value {
    json!({"type": "string", "description": about})
}
pub fn number() -> Value {
    json!({"type": "number"})
}
pub fn tick() -> Value {
    json!({"type": "integer", "minimum": 0, "description": "Which tick"})
}
/// Values for inputs, by name.
pub fn values() -> Value {
    json!({
        "type": "object",
        "description": "A number for each input, by name. Use 1 and 0 for yes and no",
        "additionalProperties": number(),
    })
}
/// An object that takes exactly these fields. All but the optional ones are
/// required.
pub fn object(fields: Value, optional: &[&str]) -> Value {
    let names = fields.as_object().into_iter().flat_map(|f| f.keys());
    let required: Vec<_> = names.filter(|f| !optional.contains(&f.as_str())).collect();
    json!({
        "type": "object",
        "required": required,
        "properties": fields,
        "additionalProperties": false,
    })
}
/// Many clients pass only the descriptions of nested fields on to the model, or
/// not even those. So the description of a list says what an item looks like.
fn list(about: &str, item: Value) -> Value {
    json!({"type": "array", "minItems": 1, "description": about, "items": item})
}
pub fn changes() -> Value {
    let item = json!({
        "does": {"type": "string", "enum": Kind::ALL},
        "name": text("Name of the input, or of any operation to correct"),
        "value": number(),
        "tick": tick(),
    });
    let about = "Made one after another, like the tools of the same names. Example: \
                 [{\"does\": \"observe\", \"name\": \"rain\", \"value\": 1}, \
                 {\"does\": \"correct\", \"name\": \"price\", \"tick\": 0, \"value\": 5}, \
                 {\"does\": \"withdraw\", \"name\": \"vote\", \"tick\": 2}]";
    let mut changes = list(about, object(item, &["value", "tick"]));
    changes["maxItems"] = json!(MOST_CHANGES);
    changes
}
pub fn operations() -> Value {
    let about = "Every input and calculation, in any order. Example: \
                 [{\"name\": \"ada\", \"does\": \"input\"}, \
                 {\"name\": \"ben\", \"does\": \"input\"}, \
                 {\"name\": \"veto\", \"does\": \"input\"}, \
                 {\"name\": \"unopposed\", \"does\": \"none\", \"reads\": [\"veto\"]}, \
                 {\"name\": \"willing\", \"does\": \"at_least\", \"needed\": 1, \
                 \"reads\": [\"ada\", \"ben\"]}, \
                 {\"name\": \"approved\", \"does\": \"and\", \
                 \"reads\": [\"willing\", \"unopposed\"]}]. \
                 input: the last value observed. \
                 at_least: 1 once as many as needed of the values read are not zero, 0 once \
                 that is impossible, and it waits in between. and, or: the same with all of \
                 them or one of them needed. \
                 none: 1 as long as no value read is known to be other than zero, else 0. It \
                 never waits, so it suits 'not' and 'nobody said'. \
                 sum, product: of each value read times its weight. A read with a weight is \
                 {\"name\": \"ada\", \"weight\": 2}. \
                 fingerprint: changes when the history behind the values read does";
    let named = json!({"type": "string"});
    let weighted = object(json!({"name": named, "weight": number()}), &[]);
    let item = json!({
        "name": text("Unique, with a letter and no ="),
        "does": {"type": "string", "enum": Does::ALL},
        "needed": {"type": "integer", "minimum": 1, "description": "Only for at_least"},
        "reads": {
            "type": "array",
            "description": "Names of what it reads",
            "items": {"oneOf": [named, weighted]},
        },
    });
    list(about, object(item, &["needed", "reads"]))
}
