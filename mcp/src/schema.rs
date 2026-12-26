//! The parts of what tools declare that they take.
use crate::arguments::MOST_CHANGES;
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
/// One change each, in the form of the tool that makes it for good.
pub fn changes() -> Value {
    let one = |name: &str, takes: Value| object(json!({ name: takes }), &[]);
    let place = || object(json!({"name": {"type": "string"}, "tick": tick()}), &[]);
    let corrected = json!({"name": {"type": "string"}, "tick": tick(), "value": number()});
    json!({
        "type": "array",
        "minItems": 1,
        "maxItems": MOST_CHANGES,
        "description": "Made one after another, each like the tool of that name",
        "items": {"oneOf": [
            one("observe", values()),
            one("correct", object(corrected, &[])),
            one("withdraw", place()),
            one("restore", place()),
        ]},
    })
}
pub fn operations() -> Value {
    let named = json!({"type": "string"});
    json!({
        "type": "array",
        "minItems": 1,
        "description": "Inputs and calculations. The order does not matter, and none \
                        may depend on itself",
        "items": {
            "type": "object",
            "required": ["name", "does"],
            "additionalProperties": false,
            "properties": {
                "name": {"type": "string", "description": "Unique, with a letter and no ="},
                "does": {
                    "description": "input: the last value observed. sum and product: of \
                                    each value read times its weight. at_least: 1 once \
                                    that many of the values read are not zero, 0 once \
                                    that is impossible. none: 1 as long as no value \
                                    read is known to be other than zero, 0 otherwise, \
                                    and it never waits. fingerprint: changes when the \
                                    history behind the values does, even if they do not",
                    "oneOf": [
                        {"enum": ["input", "sum", "product", "none", "fingerprint"]},
                        {
                            "type": "object",
                            "required": ["at_least"],
                            "additionalProperties": false,
                            "properties": {"at_least": {
                                "type": "object",
                                "required": ["needed"],
                                "additionalProperties": false,
                                "properties": {"needed": {"type": "integer", "minimum": 1}},
                            }},
                        },
                    ],
                },
                "reads": {
                    "type": "array",
                    "description": "Names to read. A weight is 1 unless given",
                    "items": {"oneOf": [named, {
                        "type": "object",
                        "required": ["name", "weight"],
                        "additionalProperties": false,
                        "properties": {"name": named, "weight": {"type": "number"}},
                    }]},
                },
            },
        },
    })
}
