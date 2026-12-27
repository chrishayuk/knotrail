//! JSON for what crosses the boundary. Hex keeps every bit.
use crate::refused::Refused;
use knotrail::{
    ordered2::{self, Body, EdgeDecl, Edit, Occurrence, Outgoing, Record},
    Pin,
};
use serde_json::{json, Value};

type Result<T> = std::result::Result<T, Refused>;

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digits = bytes.iter().flat_map(|b| [b >> 4, b & 15]);
    digits.map(|d| char::from(DIGITS[usize::from(d)])).collect()
}
fn digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}
pub(crate) fn unhex(value: &Value) -> Result<Vec<u8>> {
    let pairs = value.as_str().map(|text| text.as_bytes().chunks(2));
    let byte = |pair: &[u8]| match pair {
        [high, low] => Some(digit(*high)? << 4 | digit(*low)?),
        _ => None,
    };
    let bytes = pairs.and_then(|mut pairs| {
        pairs.try_fold(vec![], |mut bytes, pair| {
            bytes.push(byte(pair)?);
            Some(bytes)
        })
    });
    bytes.ok_or_else(|| Refused::request("bytes must be lower-case hex"))
}
pub(crate) fn pin(value: &Value) -> Result<Pin> {
    let bytes = unhex(value)?;
    let pin = bytes.try_into();
    pin.map_err(|_| Refused::request("a digest has 32 bytes"))
}
fn float(value: &Value) -> Result<f64> {
    let bits = unhex(value)?.try_into().map(u64::from_be_bytes);
    let bits = bits.map_err(|_| Refused::request("a float has 8 bytes"))?;
    Ok(f64::from_bits(bits))
}
fn bits(value: f64) -> String {
    hex(&value.to_bits().to_be_bytes())
}
pub(crate) fn text<'v>(from: &'v Value, name: &str) -> Result<&'v str> {
    from[name].as_str().ok_or_else(|| wrong(name, "text"))
}
pub(crate) fn list<'v>(from: &'v Value, name: &str) -> Result<&'v [Value]> {
    let list = from[name].as_array().map(Vec::as_slice);
    list.ok_or_else(|| wrong(name, "a list"))
}
pub(crate) fn count(from: &Value, name: &str) -> Result<u64> {
    from[name].as_u64().ok_or_else(|| wrong(name, "a count"))
}
pub(crate) fn size(from: &Value, name: &str) -> Result<usize> {
    count(from, name)?
        .try_into()
        .map_err(|_| wrong(name, "a size"))
}
fn wrong(name: &str, expected: &str) -> Refused {
    Refused::request(format!("{name} must be {expected}"))
}
/// Something that can be left out, or null.
pub(crate) fn option<'v, T>(
    value: &'v Value,
    read: impl FnOnce(&'v Value) -> Result<T>,
) -> Result<Option<T>> {
    (!value.is_null()).then(|| read(value)).transpose()
}

/// A property as it crosses: its name, its type and its value.
struct Property<'v> {
    name: &'v str,
    kind: &'v str,
    value: &'v Value,
    /// For the types that borrow bytes.
    bytes: Vec<u8>,
}
impl<'v> Property<'v> {
    fn new(property: &'v Value) -> Result<Self> {
        let strange = || Refused::request("a property is a name, a type and a value");
        let [name, kind, value] = property.as_array().map(Vec::as_slice).ok_or_else(strange)?
        else {
            return Err(strange());
        };
        let kind = kind.as_str().ok_or_else(strange)?;
        Ok(Self {
            name: name.as_str().ok_or_else(strange)?,
            kind,
            value,
            bytes: match kind {
                "bytes" => unhex(value)?,
                _ => vec![],
            },
        })
    }
    fn typed(&self) -> Result<(&str, ordered2::Value<'_>)> {
        use ordered2::Value as Typed;
        let value = self.value;
        let typed = match self.kind {
            "bool" => value.as_bool().map(Typed::Bool),
            "int" => value.as_i64().map(Typed::Int),
            "uint" => value.as_u64().map(Typed::Uint),
            "float" => Some(Typed::Float(float(value)?)),
            "text" => value.as_str().map(Typed::Text),
            "bytes" => Some(Typed::Bytes(&self.bytes)),
            "resource" => value[1]
                .as_u64()
                .map(|length| Ok::<_, Refused>(Typed::Resource(pin(&value[0])?, length)))
                .transpose()?,
            _ => None,
        };
        let typed =
            typed.ok_or_else(|| wrong(self.name, &format!("a value of type {}", self.kind)))?;
        Ok((self.name, typed))
    }
}
fn body(from: &Value) -> Result<Body> {
    let properties = list(from, "properties")?.iter().map(Property::new);
    let properties = properties.collect::<Result<Vec<_>>>()?;
    let typed = properties.iter().map(Property::typed);
    let typed = typed.collect::<Result<Vec<_>>>()?;
    Ok(Body::new(
        text(from, "label")?,
        count(from, "origin")?,
        &typed,
    )?)
}
fn declared_use(from: &Value) -> Result<EdgeDecl> {
    let port = count(from, "port")?.try_into();
    Ok(EdgeDecl {
        id: count(from, "id")?,
        target: count(from, "target")?,
        port: port.map_err(|_| wrong("port", "a 32-bit count"))?,
        weight: float(&from["weight"])?,
        body: body(from)?,
    })
}
pub(crate) fn edit(from: &Value) -> Result<Edit> {
    Ok(match text(from, "edit")? {
        "put_node" => Edit::PutNode(count(from, "id")?, body(from)?),
        "remove_node" => Edit::RemoveNode(count(from, "id")?),
        "insert_use" => Edit::InsertEdge(
            count(from, "owner")?,
            size(from, "slot")?,
            declared_use(&from["use"])?,
        ),
        "replace_use" => Edit::ReplaceEdge(declared_use(&from["use"])?),
        "remove_use" => Edit::RemoveEdge(count(from, "id")?),
        "set_row" => {
            let uses = list(from, "uses")?.iter().map(declared_use);
            Edit::SetRow(count(from, "owner")?, uses.collect::<Result<_>>()?)
        }
        other => return Err(Refused::request(format!("there is no edit {other}"))),
    })
}
fn property((name, value): (&str, ordered2::Value<'_>)) -> Value {
    use ordered2::Value as Typed;
    match value {
        Typed::Bool(v) => json!([name, "bool", v]),
        Typed::Int(v) => json!([name, "int", v]),
        Typed::Uint(v) => json!([name, "uint", v]),
        Typed::Float(v) => json!([name, "float", bits(v)]),
        Typed::Text(v) => json!([name, "text", v]),
        Typed::Bytes(v) => json!([name, "bytes", hex(v)]),
        Typed::Resource(pin, length) => json!([name, "resource", [hex(&pin), length]]),
    }
}
fn properties(record: &Record<'_>) -> Vec<Value> {
    record.properties().map(property).collect()
}
pub(crate) fn node(node: &Occurrence<'_>) -> Value {
    let record = &node.record;
    json!({
        "id": node.id,
        "label": record.label,
        "origin": record.origin,
        "properties": properties(record),
    })
}
pub(crate) fn a_use(edge: &Outgoing<'_>) -> Value {
    json!({
        "id": edge.id,
        "target": edge.target,
        "port": edge.port,
        "weight": bits(edge.weight),
        "label": edge.record.label,
        "origin": edge.record.origin,
        "properties": properties(&edge.record),
    })
}
