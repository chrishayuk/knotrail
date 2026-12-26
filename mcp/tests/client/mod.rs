//! A client that talks to a real server process.
#![allow(dead_code)] // Each test binary uses a part of it.
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{self, Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

pub const LATEST: &str = "2026-07-28";
pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// A directory that goes when the test does.
pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-mcp-{}-{count}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
pub struct Client {
    server: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}
impl Client {
    pub fn new(root: &Scratch) -> Self {
        let mut server = Command::new(env!("CARGO_BIN_EXE_knotrail-mcp"))
            .arg(&root.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: server.stdin.take(),
            output: BufReader::new(server.stdout.take().unwrap()),
            server,
        }
    }
    pub fn send(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }
    pub fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub fn raw(&mut self, method: &str, params: Value) -> Value {
        self.send(
            &json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string(),
        );
        let answer = self.receive();
        assert_eq!(
            (&answer["jsonrpc"], &answer["id"]),
            (&json!("2.0"), &json!(7))
        );
        answer
    }
    pub fn ask(&mut self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({ VERSION: LATEST });
        self.raw(method, params)
    }
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String> {
        let answer = self.ask("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &answer["result"];
        assert_eq!(result["resultType"], "complete", "{answer}");
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true {
            return Err(text.into());
        }
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(value, result["structuredContent"]);
        Ok(value)
    }
    /// Closing the input ends the server without an error.
    pub fn close(mut self) {
        self.input.take();
        assert!(self.server.wait().unwrap().success());
    }
}
pub fn entry<'a>(status: &'a Value, name: &str) -> &'a Value {
    let operations = status["operations"].as_array().unwrap();
    operations.iter().find(|o| o["name"] == name).unwrap()
}
pub fn names(value: &Value) -> Vec<&str> {
    let mut names: Vec<_> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    names.sort();
    names
}
