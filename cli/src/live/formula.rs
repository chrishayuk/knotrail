//! The calculations that a live graph can do. This is one consumer of the
//! engine, and the engine knows nothing about it.
use knotrail::{
    compute::{Call, Codec, Dependence, Evolve, Operations, Read, Wait},
    ordered2::{Body, EdgeDecl, Edit, Occurrence, Outgoing, Record, Value},
    pin, Error, Id, Pin,
};
use serde::Deserialize;

const VERSION: &[u8] = b"knotrail-cli.live.1";
/// Plans have no source records of their own to point at.
const ORIGIN: Id = 1;

mod label {
    pub const INPUT: &str = "Input";
    pub const SUM: &str = "Sum";
    pub const PRODUCT: &str = "Product";
    pub const AT_LEAST: &str = "AtLeast";
    pub const NONE: &str = "None";
    pub const CONNECT: &str = "Connect";
    pub const FINGERPRINT: &str = "Fingerprint";
}
mod property {
    pub const NAME: &str = "name";
    pub const NEEDED: &str = "needed";
    pub const BELOW: &str = "below";
    pub const FROM: &str = "from";
    pub const TO: &str = "to";
    pub const WEIGHT: &str = "weight";
    /// The use that a connection will get.
    pub const USE: &str = "use";
}
/// How an operation reads another one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It waits until there is a value.
    Needs,
    /// It can go on without a value.
    Counts,
    /// It waits like [`Self::Needs`], and then looks at how the value came
    /// about instead of the value.
    Audits,
    /// The value one tick earlier.
    Yesterday,
}
impl Role {
    const ALL: [Self; 4] = [Self::Needs, Self::Counts, Self::Audits, Self::Yesterday];
    const fn name(self) -> &'static str {
        match self {
            Self::Needs => "NEEDS",
            Self::Counts => "COUNTS",
            Self::Audits => "AUDITS",
            Self::Yesterday => "YESTERDAY",
        }
    }
    pub fn of(edge: &Outgoing<'_>) -> Option<Self> {
        let is_named = |role: &Self| role.name() == edge.record.label;
        Self::ALL.into_iter().find(is_named)
    }
}
/// What an operation does with the values it reads.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Does {
    /// Keeps the last value observed.
    Input,
    /// Adds each value times its weight.
    Sum,
    /// Multiplies each value times its weight.
    Product,
    /// One if enough values are not zero, zero if that is out of reach.
    AtLeast { needed: u64 },
    /// One as long as nothing it reads is known to be other than zero. What
    /// has no value yet does not count, so this never waits.
    None,
    /// The first time its weighted sum is below a bound, lets one operation
    /// read another from the next tick on.
    Connect {
        below: f64,
        from: Id,
        to: Id,
        #[serde(default = "unweighted")]
        weight: f64,
    },
    /// A number that stands for everything behind what this reads. It changes
    /// when the way there does, even if the values stay the same.
    Fingerprint,
}
pub const fn unweighted() -> f64 {
    1.0
}
impl Does {
    /// The role in which this reads the operations a plan names.
    pub const fn role(self) -> Role {
        match self {
            Self::AtLeast { .. } | Self::None => Role::Counts,
            Self::Fingerprint => Role::Audits,
            _ => Role::Needs,
        }
    }
    /// Whether this depends on its own value one tick earlier.
    pub const fn remembers(self) -> bool {
        matches!(self, Self::Input | Self::Connect { .. })
    }
    /// The declaration to store. The use is only for a connection.
    pub fn body(self, name: &str, connection: Id) -> Result<Body, Error> {
        let name = (property::NAME, Value::Text(name));
        let plain = |label| Body::new(label, ORIGIN, &[name]);
        match self {
            Self::Input => plain(label::INPUT),
            Self::Sum => plain(label::SUM),
            Self::Product => plain(label::PRODUCT),
            Self::Fingerprint => plain(label::FINGERPRINT),
            Self::None => plain(label::NONE),
            Self::AtLeast { needed } => {
                let needed = (property::NEEDED, Value::Uint(needed));
                Body::new(label::AT_LEAST, ORIGIN, &[name, needed])
            }
            Self::Connect {
                below,
                from,
                to,
                weight,
            } => {
                let properties = [
                    name,
                    (property::BELOW, Value::Float(below)),
                    (property::FROM, Value::Uint(from)),
                    (property::TO, Value::Uint(to)),
                    (property::WEIGHT, Value::Float(weight)),
                    (property::USE, Value::Uint(connection)),
                ];
                Body::new(label::CONNECT, ORIGIN, &properties)
            }
        }
    }
    fn of(record: &Record<'_>) -> Option<Self> {
        Some(match record.label {
            label::INPUT => Self::Input,
            label::SUM => Self::Sum,
            label::PRODUCT => Self::Product,
            label::FINGERPRINT => Self::Fingerprint,
            label::NONE => Self::None,
            label::AT_LEAST => Self::AtLeast {
                needed: whole(record, property::NEEDED)?,
            },
            label::CONNECT => Self::Connect {
                below: number(record, property::BELOW)?,
                from: whole(record, property::FROM)?,
                to: whole(record, property::TO)?,
                weight: number(record, property::WEIGHT)?,
            },
            _ => return None,
        })
    }
}
fn whole(record: &Record<'_>, name: &str) -> Option<u64> {
    match record.get(name)? {
        Value::Uint(value) => Some(value),
        _ => None,
    }
}
fn number(record: &Record<'_>, name: &str) -> Option<f64> {
    match record.get(name)? {
        Value::Float(value) => Some(value),
        _ => None,
    }
}
pub fn name<'a>(node: &Occurrence<'a>) -> &'a str {
    match node.record.get(property::NAME) {
        Some(Value::Text(name)) => name,
        _ => "",
    }
}
pub fn is_input(node: &Occurrence<'_>) -> bool {
    Does::of(&node.record) == Some(Does::Input)
}
pub fn reads(id: Id, target: Id, weight: f64, role: Role) -> Result<EdgeDecl, Error> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role.name(), ORIGIN, &[])?,
    })
}

const NO: f64 = 0.0;
const YES: f64 = 1.0;
/// How far a connection has got.
mod connection {
    pub const OPEN: f64 = 0.0;
    pub const MADE_NOW: f64 = 1.0;
    pub const MADE: f64 = 2.0;
}
/// How many votes are in favour and how many are still to come.
fn votes(call: &Call<'_, f64>) -> (u64, u64) {
    let count = |is_counted: fn(&Read<'_, f64>) -> bool| {
        let inputs = call.inputs.iter();
        inputs.filter(|input| is_counted(&input.read())).count() as u64
    };
    (
        count(|read| matches!(read, Read::Value(vote) if **vote != NO)),
        count(|read| matches!(read, Read::Pending)),
    )
}
/// The first bytes of a digest of every history read.
fn fingerprint(call: &Call<'_, f64>) -> f64 {
    let histories = call.inputs.iter().filter_map(|input| input.history());
    let [a, b, c, d, ..] = pin(&histories.flatten().collect::<Vec<_>>());
    u32::from_le_bytes([a, b, c, d]).into()
}
pub struct Formulas;
impl Operations for Formulas {
    type Value = f64;
    type Error = String;
    fn version(&self) -> Pin {
        pin(VERSION)
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&Bits.encode(value))
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (Role::of(edge) == Some(Role::Yesterday)).into()
    }
    /// A number is everything its reader could see, unless that reader audits.
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match Role::of(edge) {
            Some(Role::Audits) => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        !matches!(Role::of(edge), Some(Role::Needs | Role::Audits))
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let is_known = |input: &knotrail::compute::Input<'_, f64>| input.value().is_some();
        Ok(match Does::of(&call.node.record) {
            Some(Does::Input) if call.observed.is_none() && !call.inputs.iter().any(is_known) => {
                vec![Wait::Observation]
            }
            Some(Does::AtLeast { needed }) => {
                let (yes, open) = votes(call);
                let is_undecided = yes < needed && yes + open >= needed;
                let missing = call
                    .inputs
                    .iter()
                    .filter(|input| is_undecided && !is_known(input));
                missing.map(|input| Wait::Use(input.edge.id)).collect()
            }
            _ => vec![],
        })
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, String> {
        let does = Does::of(&call.node.record).ok_or("unknown operation")?;
        let of = |role| {
            let inputs = call.inputs.iter();
            let inputs = inputs.filter(move |input| Role::of(&input.edge) == Some(role));
            inputs.filter_map(|input| Some(input.edge.weight * input.value()?))
        };
        let yesterday = of(Role::Yesterday).next();
        let value = match does {
            Does::Input => call.observed.copied().or(yesterday).ok_or("no value")?,
            // Starts from +0 so that no inputs and all zero inputs agree.
            Does::Sum => of(Role::Needs).fold(0.0, |sum, value| sum + value),
            Does::Product => of(Role::Needs).product(),
            Does::Fingerprint => fingerprint(&call),
            Does::AtLeast { needed } if votes(&call).0 >= needed => YES,
            Does::None if votes(&call).0 == 0 => YES,
            Does::AtLeast { .. } | Does::None => NO,
            Does::Connect { .. } if yesterday.is_some_and(|state| state != connection::OPEN) => {
                connection::MADE
            }
            Does::Connect { below, .. } if of(Role::Needs).sum::<f64>() < below => {
                connection::MADE_NOW
            }
            Does::Connect { .. } => connection::OPEN,
        };
        let is_usable = value.is_finite();
        is_usable
            .then_some(value)
            .ok_or("the result is not a finite number".into())
    }
}
impl Evolve for Formulas {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        matches!(Does::of(&node.record), Some(Does::Connect { .. }))
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let Some(Does::Connect {
            from, to, weight, ..
        }) = Does::of(&node.record)
        else {
            return vec![];
        };
        let id = whole(&node.record, property::USE).filter(|_| *value == connection::MADE_NOW);
        let edge = id.and_then(|id| reads(id, from, weight, Role::Needs).ok());
        edge.map(|edge| Edit::InsertEdge(to, 0, edge))
            .into_iter()
            .collect()
    }
}
/// Every bit of a number.
pub struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        pin(b"binary64, little endian")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_le_bytes(bytes.try_into().ok()?))
    }
}
