//! Spells out graphs as text, just as scripts/ordered2_reader.py does.
use knotrail::{ordered2::*, snapshot::Pin};

pub fn hex(pin: Pin) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}
/// Text as UTF-8 bytes and floats as bits, so that nothing is rounded.
fn value(value: Value<'_>) -> String {
    let bytes = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    match value {
        Value::Bool(v) => format!("bool {v}"),
        Value::Int(v) => format!("int {v}"),
        Value::Uint(v) => format!("uint {v}"),
        Value::Float(v) => format!("float {:016x}", v.to_bits()),
        Value::Text(v) => format!("text {}", bytes(v.as_bytes())),
        Value::Bytes(v) => format!("bytes {}", bytes(v)),
        Value::Resource(pin, len) => format!("resource {} {len}", hex(pin)),
    }
}
pub fn list(graph: &Graph<'_>) -> String {
    let record = |r: Record<'_>| {
        let line = |(name, v): (&str, _)| format!("  {name} {}\n", value(v));
        let properties: String = r.properties().map(line).collect();
        format!("{} {}\n{properties}", r.origin, r.label)
    };
    let mut out = String::new();
    for node in graph.nodes().unwrap() {
        out += &format!("node {} {}", node.id, record(node.record));
        for u in graph.row(node.id).unwrap().uses() {
            let weight = u.weight.to_bits();
            out += &format!(
                "use {} {} {} {} {weight:016x} {}",
                u.slot,
                u.id,
                u.target,
                u.port,
                record(u.record)
            );
        }
    }
    out
}
