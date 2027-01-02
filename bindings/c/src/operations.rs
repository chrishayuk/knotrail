//! The host's functions as operations of the engine.
use crate::{
    boundary::Host,
    refused::Refused,
    wire::{a_use, count, flag, hex, list, node, only, option, pin, text, unhex},
};
use knotrail::{
    compute::{Call, Codec, Dependence, Input, Methods, Operations, Read, Wait},
    ordered2::{Occurrence, Outgoing},
    Id, Pin,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
};

/// Values by identity.
pub(crate) type Kept = Arc<Mutex<HashMap<Pin, Vec<u8>>>>;

/// What uses with one label mean. Declared up front instead of asked, because
/// the engine looks at every use, and an answer must not change anyway.
#[derive(Clone)]
struct Role {
    delay: u64,
    is_candidate: bool,
    accepts_pending: bool,
    dependence: Dependence,
}
/// Operations that the host runs. Values are bytes that only the host reads.
pub(crate) struct Hosted {
    version: Pin,
    roles: HashMap<String, Role>,
    /// By the label of the occurrence.
    methods: HashMap<String, Pin>,
    /// Labels of occurrences that wait until something is observed there.
    observed: HashSet<String>,
    selects: bool,
    waits: bool,
    host: Mutex<Option<Host>>,
    /// Where to keep every value, for evidence that has only identities.
    kept: Option<Kept>,
    /// Results that are known already, by occurrence. Nobody is asked for these.
    known: Mutex<HashMap<Id, Vec<u8>>>,
}
fn entries<T>(
    from: &Value,
    name: &str,
    read: impl Fn(&Value) -> Result<T, Refused>,
) -> Result<HashMap<String, T>, Refused> {
    let entries = option(&from[name], |value| {
        let entries = value.as_object();
        entries.ok_or_else(|| Refused::request(format!("{name} must be an object")))
    })?;
    let entries = entries.into_iter().flatten();
    entries
        .map(|(key, v)| Ok((key.clone(), read(v)?)))
        .collect()
}
fn role(from: &Value) -> Result<Role, Refused> {
    let fields = ["delay", "candidate", "accepts_pending", "value_only"];
    only(from, "a role", &fields)?;
    Ok(Role {
        delay: option(&from["delay"], |_| count(from, "delay"))?.unwrap_or(0),
        is_candidate: flag(from, "candidate")?,
        accepts_pending: flag(from, "accepts_pending")?,
        dependence: match flag(from, "value_only")? {
            true => Dependence::Value,
            false => Dependence::History,
        },
    })
}
impl Hosted {
    pub fn new(from: &Value) -> Result<Self, Refused> {
        let fields = [
            "version", "roles", "methods", "observed", "selects", "waits",
        ];
        only(from, "operations", &fields)?;
        Ok(Self {
            version: pin(&from["version"])?,
            roles: entries(from, "roles", role)?,
            methods: entries(from, "methods", pin)?,
            observed: option(&from["observed"], |_| labels(from, "observed"))?.unwrap_or_default(),
            selects: flag(from, "selects")?,
            waits: flag(from, "waits")?,
            host: Mutex::default(),
            kept: None,
            known: Mutex::default(),
        })
    }
    /// The same operations for another session, with a host of their own.
    pub fn twin(&self, host: Option<Host>, kept: &Kept) -> Self {
        Self {
            kept: Some(kept.clone()),
            ..self.another(host)
        }
    }
    /// The same operations once more, with nothing kept or known.
    pub fn another(&self, host: Option<Host>) -> Self {
        Self {
            version: self.version,
            roles: self.roles.clone(),
            methods: self.methods.clone(),
            observed: self.observed.clone(),
            selects: self.selects,
            waits: self.waits,
            host: Mutex::new(host),
            kept: None,
            known: Mutex::default(),
        }
    }
    /// Take these as the results of whatever runs from now on. Whoever says so has
    /// to compare the causes afterwards.
    pub fn take_as_known(&self, known: HashMap<Id, Vec<u8>>) {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner) = known;
    }
    /// Use this host from now on, or none.
    pub fn attach(&self, host: Option<Host>) {
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = host;
    }
    #[cfg(test)]
    pub fn is_attached(&self) -> bool {
        self.host.lock().unwrap().is_some()
    }
    fn role(&self, edge: &Outgoing<'_>) -> Option<&Role> {
        self.roles.get(edge.record.label)
    }
    /// The reply has this field, or an error.
    fn ask(&self, what: &str, field: &str, call: &Call<'_, Vec<u8>>) -> Result<Value, String> {
        let host = *self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let host = host.ok_or("this call came without a function to run operations")?;
        let request = json!({
            "ask": what,
            "node": node(&call.node),
            "inputs": call.inputs.iter().map(input).collect::<Vec<_>>(),
            "observed": call.observed.map(|value| hex(value)),
        });
        let reply = host.ask(request.to_string().as_bytes());
        let reply = reply.ok_or("the length of the reply is impossible")?;
        let reply: Value = serde_json::from_slice(&reply)
            .map_err(|error| format!("the reply to {what} cannot be read: {error}"))?;
        only(&reply, &format!("the reply to {what}"), &[field, "error"]).map_err(message)?;
        match &reply["error"] {
            Value::Null => Ok(reply),
            Value::String(error) => Err(error.clone()),
            _ => Err("error must be text".into()),
        }
    }
}
fn labels(from: &Value, name: &str) -> Result<HashSet<String>, Refused> {
    let labels = list(from, name)?.iter().map(Value::as_str);
    let labels: Option<_> = labels.map(|label| label.map(String::from)).collect();
    labels.ok_or_else(|| Refused::request(format!("{name} must be a list of labels")))
}
fn message(refused: Refused) -> String {
    let message = text(&refused.0, "message").map(String::from);
    message.unwrap_or_default()
}
fn wait(from: &Value) -> Result<Wait, String> {
    match from.as_str() {
        Some("observation") => Ok(Wait::Observation),
        Some("declaration") => Ok(Wait::Declaration),
        _ => match from.as_u64() {
            Some(id) => Ok(Wait::Use(id)),
            None => Err("a wait is observation, declaration or the ID of a use".into()),
        },
    }
}
pub(crate) fn named(wait: &Wait) -> Value {
    match wait {
        Wait::Observation => "observation".into(),
        Wait::Declaration => "declaration".into(),
        Wait::Use(id) => (*id).into(),
        Wait::Topic(_) => "topic".into(),
    }
}
fn input(input: &Input<'_, Vec<u8>>) -> Value {
    let (read, value) = match input.read() {
        Read::Value(value) => ("value", Some(hex(value))),
        Read::BeforeStart => ("before_start", None),
        Read::Blocked => ("blocked", None),
        Read::Pending => ("pending", None),
    };
    let mut out = a_use(&input.edge);
    out["read"] = read.into();
    out["value"] = value.into();
    out["history"] = input.history().map(|pin| hex(&pin)).into();
    out
}
/// The host declares them by label, so what it declared names them all.
impl Methods for Hosted {
    fn name(&self) -> Pin {
        let mut all: Vec<_> = self.methods.iter().collect();
        all.sort_unstable();
        let mut bytes = vec![];
        for (label, method) in all {
            bytes.extend((label.len() as u64).to_le_bytes());
            bytes.extend(label.as_bytes());
            bytes.extend(method);
        }
        knotrail::pin(&bytes)
    }
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin> {
        self.methods.get(node.record.label).copied()
    }
}
impl Operations for Hosted {
    type Value = Vec<u8>;
    type Error = String;
    fn version(&self) -> Pin {
        self.version
    }
    fn methods(&self) -> Option<&dyn Methods> {
        (!self.methods.is_empty()).then_some(self)
    }
    fn run(&self, call: Call<'_, Vec<u8>>) -> Result<Vec<u8>, String> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(value) = known.get(&call.node.id) {
            // The engine notes what is read, and a change of anything else runs nothing.
            // The host is told of every input, so this one was made from all of them.
            call.inputs.iter().for_each(|one| _ = input(one));
            return Ok(value.clone());
        }
        drop(known);
        let reply = self.ask("run", "value", &call)?;
        unhex(&reply["value"]).map_err(message)
    }
    fn identity(&self, value: &Vec<u8>) -> Pin {
        let identity = knotrail::pin(value);
        if let Some(kept) = &self.kept {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.entry(identity).or_insert_with(|| value.clone());
        }
        identity
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.role(edge).map_or(0, |role| role.delay)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        self.role(edge).is_some_and(|role| role.is_candidate)
    }
    fn select(&self, call: &Call<'_, Vec<u8>>) -> Result<Vec<Id>, String> {
        let mut candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        if !self.selects {
            return Ok(candidates.map(|i| i.edge.id).collect());
        }
        if candidates.next().is_none() {
            return Ok(vec![]);
        }
        let reply = self.ask("select", "uses", call)?;
        let uses = list(&reply, "uses").map_err(message)?.iter();
        let ids: Option<_> = uses.map(Value::as_u64).collect();
        ids.ok_or_else(|| "a selected use is named by its ID".into())
    }
    fn waits(&self, call: &Call<'_, Vec<u8>>) -> Result<Vec<Wait>, String> {
        if call.observed.is_none() && self.observed.contains(call.node.record.label) {
            return Ok(vec![Wait::Observation]);
        }
        if !self.waits {
            return Ok(vec![]);
        }
        let reply = self.ask("waits", "waits", call)?;
        let waits = list(&reply, "waits").map_err(message)?;
        waits.iter().map(wait).collect()
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.role(edge).is_some_and(|role| role.accepts_pending)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        self.role(edge)
            .map(|role| role.dependence)
            .unwrap_or_default()
    }
    fn size(&self, value: &Vec<u8>) -> usize {
        size_of_val(value) + value.len()
    }
}
/// Values are bytes already.
pub(crate) struct Raw;
impl Codec for Raw {
    type Value = Vec<u8>;
    fn version(&self) -> Pin {
        knotrail::pin(b"the bytes themselves")
    }
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
