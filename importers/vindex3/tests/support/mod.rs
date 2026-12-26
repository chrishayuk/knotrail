//! A tiny container written from scratch.
use knotrail::{
    ordered2::{commit, Graph, Store},
    snapshot::{pin, Pin},
};
use knotrail_import::Model;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

pub const CONTRACT: &str = "f32, left to right";
pub const EMBEDDING: &str = "model.embedding@F32";
pub const HEAD: &str = "model.head@F32";

pub fn hex(bytes: &[u8]) -> String {
    pin(bytes).map(|b| format!("{b:02x}")).concat()
}
pub fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
/// A directory that goes away with the test.
pub struct Dir(pub PathBuf);
impl Dir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("knotrail-vindex3-{}-{next}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub struct Stored {
    pub key: &'static str,
    pub header: Value,
    pub payload: Vec<u8>,
}
/// A container before it is written.
pub struct Fixture {
    pub segments: Vec<Stored>,
    pub nodes: Value,
    pub output: u32,
}
fn stored(key: &'static str, tensor: &str, shape: &[u64], values: &[f32]) -> Stored {
    let payload = floats(values);
    let tensors = json!([{
        "name": tensor, "dtype": "F32", "shape": shape, "offset": 0, "len": payload.len()
    }]);
    Stored {
        key,
        header: json!({"schema": 1, "representation": key, "tensors": tensors}),
        payload,
    }
}
impl Fixture {
    /// Two rows are looked up. The first is added twice, so order and repeats
    /// matter to the graph. Half the sum is multiplied with a matrix.
    pub fn new() -> Self {
        Self {
            segments: vec![
                stored(EMBEDDING, "e", &[2, 2], &[1.0, 2.0, 3.0, 4.0]),
                stored(HEAD, "w", &[2, 2], &[1.0, 0.0, 0.5, -1.0]),
            ],
            nodes: json!([
                {"id": 5, "inputs": [4], "op": {"op": "express", "key": "w"}},
                {"id": 4, "inputs": [3], "op": {"op": "scale", "value": 0.5}},
                {"id": 3, "inputs": [1, 2, 1], "op": {"op": "add"}},
                {"id": 2, "inputs": [], "op": {"op": "lookup", "key": "e"}},
                {"id": 1, "inputs": [], "op": {"op": "lookup", "key": "e"}}
            ]),
            output: 5,
        }
    }
    pub fn write(&self) -> Dir {
        self.write_as(|_, _| ())
    }
    /// Change the metadata before it is written. Digests of the segments are
    /// those of the fixture. That of the graph is computed last.
    pub fn write_as(&self, change: impl FnOnce(&mut Value, &mut Value)) -> Dir {
        let dir = Dir::new();
        fs::create_dir(dir.0.join("segments")).unwrap();
        fs::write(dir.0.join("words.txt"), WORDS).unwrap();
        let (mut stored, mut objects) = (json!({}), BTreeMap::<_, Vec<Value>>::new());
        for segment in &self.segments {
            let (object, encoding) = segment.key.split_once('@').unwrap();
            let path = format!("segments/{}.bin", segment.key);
            let header = segment.header.to_string();
            let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
            bytes.extend(header.as_bytes());
            bytes.extend(&segment.payload);
            fs::write(dir.0.join(&path), &bytes).unwrap();
            stored[segment.key] = json!({
                "object": object, "encoding": encoding, "segment": path,
                "tensor_count": segment.header["tensors"].as_array().unwrap().len(),
                "payload_bytes": segment.payload.len(),
                "payload_sha256": hex(&segment.payload), "segment_sha256": hex(&bytes)
            });
            let encoding = json!({"encoding": encoding, "fidelity": "canonical"});
            objects.entry(object).or_default().push(encoding);
        }
        let objects = objects.into_iter();
        let objects: Vec<_> = objects
            .map(|(id, r)| json!({"id": id, "representations": r}))
            .collect();
        let program = json!({"nodes": self.nodes, "output": self.output, "policy": CONTRACT});
        let mut graph = json!({
            "schema": 6, "components": [], "objects": objects, "edges": [],
            "required_semantics": "tensor-rows/1",
            "admission": {
                "format": "qlm-fblock-checkpoint", "format_version": 3,
                "checkpoint_id": "example", "arrays": {}, "data": {}, "provenance": {},
                "vocab": {"file": "words.txt", "sha256": hex(WORDS), "size": 2},
                "config": {
                    "requires": ["tensor-rows/1"], "policies": {"commit": null},
                    "tensor_rows": {"program": program, "segments": stored}
                }
            }
        });
        let mut index = json!({
            "version": 4, "model": "example", "system_graph": "system_graph.json",
            "representations": stored
        });
        change(&mut index, &mut graph);
        let graph = graph.to_string();
        if index["system_graph_sha256"].is_null() {
            index["system_graph_sha256"] = json!(hex(graph.as_bytes()));
        }
        fs::write(dir.0.join("system_graph.json"), graph).unwrap();
        fs::write(dir.0.join("index.json"), index.to_string()).unwrap();
        dir
    }
}
/// Leave only the list of tensors.
pub fn without_program(graph: &mut Value) {
    let graph = graph.as_object_mut().unwrap();
    graph.remove("admission");
    graph.remove("required_semantics");
}
const WORDS: &[u8] = b"a\nb\n";

/// Declare a model on top of what the store holds.
pub fn declare(store: &mut Store<'_>, parents: &[Pin], model: &Model) -> Pin {
    let next = commit(store, parents, &model.edits().unwrap()).unwrap();
    next.admit(store).unwrap()
}
pub fn open<'a>(store: &'a Store<'a>, commit: Pin) -> Graph<'a> {
    Graph::open(store, commit).unwrap()
}
