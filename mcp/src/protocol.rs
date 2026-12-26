//! What MCP asks of a server that only has tools. Knows nothing about graphs.
//!
//! Clients up to 2025-11-25 open a session with `initialize`. Later ones say
//! their version in each request. Both are served.
use crate::{
    graphs::Graphs,
    tools::{self, Tool},
};
use serde_json::{json, Value};

/// Versions in which each request names its version.
const PER_REQUEST: [&str; 1] = ["2026-07-28"];
/// Versions that begin with a handshake, latest first.
const HANDSHAKE: [&str; 2] = ["2025-11-25", "2025-06-18"];
const INSTRUCTIONS: &str = "A graph holds named inputs and the calculations that \
depend on them. Create one, then observe inputs as you learn them. Leave out what you \
do not know, because 0 says that it is known to be no. What lacks an input waits and \
says for what. Correct an earlier observation that was wrong, and withdraw one that is \
unknown after all, instead of starting again: only what depends on it is worked out \
again.";
/// How long a client may keep the list of tools, which never changes.
const KEEP_MILLIS: u64 = 3_600_000;

mod method {
    pub const INITIALIZE: &str = "initialize";
    pub const PING: &str = "ping";
    pub const DISCOVER: &str = "server/discover";
    pub const LIST: &str = "tools/list";
    pub const CALL: &str = "tools/call";
}
mod field {
    pub const METHOD: &str = "method";
    pub const RESULT: &str = "result";
    pub const ERROR: &str = "error";
}
mod meta {
    pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
    pub const SERVER: &str = "io.modelcontextprotocol/serverInfo";
}
/// An error of the protocol, not of a tool.
#[derive(Debug)]
struct Fault {
    code: i64,
    message: String,
    data: Option<Value>,
}
impl Fault {
    const NOT_JSON: i64 = -32700;
    const NOT_A_REQUEST: i64 = -32600;
    const NO_METHOD: i64 = -32601;
    const WRONG_PARAMS: i64 = -32602;
    const WRONG_VERSION: i64 = -32022;

    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Era {
    Handshake,
    PerRequest,
}
pub struct Server {
    graphs: Graphs,
    is_open: bool,
}
impl Server {
    pub fn new(graphs: Graphs) -> Self {
        Self {
            graphs,
            is_open: false,
        }
    }
    /// The answer to a message that was too long to read.
    pub fn too_long(&self, most: u64) -> Value {
        let fault = format!("a message is longer than {most} bytes");
        reply(Value::Null, Err(Fault::new(Fault::NOT_A_REQUEST, fault)))
    }
    /// The answer to one message. A notification has none.
    pub fn answer(&mut self, message: &[u8]) -> Option<Value> {
        let Ok(message) = serde_json::from_slice::<Value>(message) else {
            let fault = Fault::new(Fault::NOT_JSON, "expected one JSON message per line");
            return Some(reply(Value::Null, Err(fault)));
        };
        let id = message.get("id").cloned();
        let is_response = [field::RESULT, field::ERROR]
            .iter()
            .any(|field| message.get(field).is_some());
        if is_response && message.get(field::METHOD).is_none() {
            // An answer to something this server never asked. Answers get none.
            return None;
        }
        let Some(method) = message.get(field::METHOD).and_then(Value::as_str) else {
            let fault = Fault::new(Fault::NOT_A_REQUEST, "expected a method");
            return Some(reply(id.unwrap_or(Value::Null), Err(fault)));
        };
        let id = id?;
        let params = message.get("params").unwrap_or(&Value::Null);
        Some(reply(id, self.result(method, params)))
    }
    fn result(&mut self, method: &str, params: &Value) -> Result<Value, Fault> {
        if method == method::INITIALIZE {
            self.is_open = true;
            return Ok(opened(params));
        }
        let era = self.era(params)?;
        let mut result = match (method, era) {
            (method::PING, Era::Handshake) => json!({}),
            (method::DISCOVER, Era::PerRequest) => discovered(),
            (method::LIST, _) => listed(era),
            (method::CALL, _) => self.call(params)?,
            _ => return Err(Fault::new(Fault::NO_METHOD, format!("no method {method}"))),
        };
        if era == Era::PerRequest {
            result["resultType"] = json!("complete");
            result["_meta"] = json!({ meta::SERVER: identity() });
        }
        Ok(result)
    }
    fn era(&self, params: &Value) -> Result<Era, Fault> {
        let version = params.get("_meta").and_then(|m| m.get(meta::VERSION));
        match version.map(|version| version.as_str().unwrap_or_default()) {
            Some(version) if PER_REQUEST.contains(&version) => Ok(Era::PerRequest),
            None if self.is_open => Ok(Era::Handshake),
            requested => Err(Fault {
                data: Some(json!({"supported": supported(), "requested": requested})),
                ..Fault::new(Fault::WRONG_VERSION, "Unsupported protocol version")
            }),
        }
    }
    fn call(&self, params: &Value) -> Result<Value, Fault> {
        let wrong = |message: String| Fault::new(Fault::WRONG_PARAMS, message);
        let name = params.get("name").and_then(Value::as_str);
        let name = name.ok_or_else(|| wrong("expected the name of a tool".into()))?;
        let tool = Tool::named(name).ok_or_else(|| wrong(format!("no tool {name}")))?;
        let given = params.get("arguments").cloned();
        // What the tool refuses is a result, so that the model can react to it.
        Ok(match tool.run(&self.graphs, given.unwrap_or(json!({}))) {
            Ok(value) => json!({
                "content": [{"type": "text", "text": value.to_string()}],
                "structuredContent": value,
                "isError": false,
            }),
            Err(reason) => json!({
                "content": [{"type": "text", "text": reason}],
                "isError": true,
            }),
        })
    }
}
fn identity() -> Value {
    json!({"name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")})
}
fn supported() -> Vec<&'static str> {
    PER_REQUEST.into_iter().chain(HANDSHAKE).collect()
}
fn opened(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let same = HANDSHAKE.into_iter().find(|v| Some(*v) == asked);
    json!({
        "protocolVersion": same.unwrap_or(HANDSHAKE[0]),
        "capabilities": {"tools": {}},
        "serverInfo": identity(),
        "instructions": INSTRUCTIONS,
    })
}
fn discovered() -> Value {
    keep(json!({
        "supportedVersions": supported(),
        "capabilities": {"tools": {}},
        "instructions": INSTRUCTIONS,
    }))
}
fn listed(era: Era) -> Value {
    let list = json!({"tools": tools::ALL.map(Tool::declaration)});
    match era {
        Era::PerRequest => keep(list),
        Era::Handshake => list,
    }
}
fn keep(mut result: Value) -> Value {
    result["ttlMs"] = json!(KEEP_MILLIS);
    result["cacheScope"] = json!("public");
    result
}
fn reply(id: Value, result: Result<Value, Fault>) -> Value {
    match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(fault) => {
            let mut error = json!({"code": fault.code, "message": fault.message});
            if let Some(data) = fault.data {
                error["data"] = data;
            }
            json!({"jsonrpc": "2.0", "id": id, "error": error})
        }
    }
}
