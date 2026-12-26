//! What is not understood or does not agree is refused, and nothing is copied.
mod support;
use knotrail::ordered2::Store;
use knotrail_import::{Attribute, Part};
use knotrail_vindex3::{Container, Refusal};
use serde_json::{json, Value};
use std::fs;
use support::*;

fn refusal(dir: &Dir) -> String {
    match Container::open(&dir.0) {
        Ok(_) => "accepted".into(),
        Err(refusal) => refusal.to_string(),
    }
}
/// Change the text of the system graph as no JSON value can say it, and name
/// its new digest in the index.
fn rewrite_graph(dir: &Dir, change: impl FnOnce(&str) -> String) {
    let path = dir.0.join("system_graph.json");
    let text = fs::read_to_string(&path).unwrap();
    let changed = change(&text);
    assert_ne!(text, changed);
    fs::write(&path, &changed).unwrap();
    let index = dir.0.join("index.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    stored["system_graph_sha256"] = json!(hex(changed.as_bytes()));
    fs::write(index, stored.to_string()).unwrap();
}
#[test]
fn unknown_or_contradictory_declarations_are_refused() {
    type Change = fn(&mut Value, &mut Value);
    fn config(graph: &mut Value) -> &mut Value {
        &mut graph["admission"]["config"]
    }
    fn node(graph: &mut Value, at: usize) -> &mut Value {
        &mut config(graph)["tensor_rows"]["program"]["nodes"][at]
    }
    let cases: &[(&str, Change)] = &[
        ("index version 5", |i, _| i["version"] = json!(5)),
        ("system graph 7", |_, g| g["schema"] = json!(7)),
        ("wrong digest", |i, _| {
            i["system_graph_sha256"] = json!("0".repeat(64))
        }),
        ("64-digit", |i, _| {
            i["system_graph_sha256"] = json!("0".repeat(63))
        }),
        ("file name", |i, _| {
            i["system_graph"] = json!("../system_graph.json")
        }),
        ("required semantics", |_, g| {
            g["required_semantics"] = json!("tensor-rows/2")
        }),
        ("required_ir", |_, g| g["required_ir"] = json!({})),
        ("required_codec", |i, _| i["required_codec"] = json!("x")),
        ("come together", |_, g| g["admission"] = json!(null)),
        ("come together", |_, g| {
            g["required_semantics"] = json!(null)
        }),
        ("edges next to a program", |_, g| g["edges"] = json!([{}])),
        ("variants next to a program", |i, _| {
            i["variants"] = json!({"a": 1})
        }),
        ("policy commit", |_, g| {
            config(g)["policies"]["commit"] = json!("greedy")
        }),
        ("program requires", |_, g| {
            config(g)["requires"] = json!(["tensor-rows/1", "x"])
        }),
        ("array a", |_, g| {
            g["admission"]["arrays"] = json!({"a": {}})
        }),
        ("checkpoint", |_, g| {
            g["admission"]["format_version"] = json!(4)
        }),
        ("unknown field", |_, g| g["admission"]["extra"] = json!(1)),
        ("unknown field", |_, g| node(g, 0)["extra"] = json!(1)),
        ("of the program and of the index", |i, _| {
            i["representations"][HEAD]["compiled_from"] = json!(EMBEDDING)
        }),
        ("not declared", |_, g| {
            g["objects"][0]["id"] = json!("other")
        }),
        ("not stored", |_, g| {
            let all = g["objects"].as_array_mut().unwrap();
            all.push(json!({"id": "x", "representations": [{"encoding": "F32"}]}));
        }),
        ("declared twice", |_, g| {
            g["objects"][1] = g["objects"][0].clone()
        }),
        ("reads a later one", |_, g| {
            node(g, 2)["inputs"] = json!([1, 3])
        }),
        ("operation 5 does not exist", |_, g| {
            node(g, 0)["id"] = json!(6)
        }),
        ("not unique", |_, g| {
            let nodes = &mut config(g)["tensor_rows"]["program"]["nodes"];
            let again = nodes[4].clone();
            nodes.as_array_mut().unwrap().push(again);
        }),
        ("operation 1 does not exist", |_, g| {
            node(g, 4)["id"] = json!(0)
        }),
        ("no tensor named x", |_, g| {
            node(g, 0)["op"]["key"] = json!("x")
        }),
        ("tensor of operation 5", |_, g| {
            node(g, 0)["op"]["key"] = json!(["w"])
        }),
        ("attribute value", |_, g| {
            node(g, 1)["op"]["value"] = json!({"a": 1})
        }),
        ("attribute value", |_, g| {
            node(g, 1)["op"]["value"] = json!(null)
        }),
        ("attribute value", |_, g| {
            node(g, 1)["op"]["value"] = json!([1, -1])
        }),
        ("cannot be stored", |_, g| {
            node(g, 1)["op"]["two words"] = json!(1)
        }),
    ];
    for (expected, change) in cases {
        let refused = refusal(&Fixture::new().write_as(change));
        assert!(refused.contains(expected), "{expected}: {refused}");
    }
}
#[test]
fn segments_must_be_exact() {
    type Change = fn(&mut Stored);
    let cases: &[(&str, Change)] = &[
        ("header schema", |s| s.header["schema"] = json!(2)),
        ("name of segment", |s| {
            s.header["representation"] = json!(HEAD)
        }),
        ("extent", |s| {
            s.header["tensors"][0]["offset"] = json!(4);
            s.header["tensors"][0]["len"] = json!(12);
        }),
        ("extent", |s| s.header["tensors"][0]["len"] = json!(17)),
        ("extent", |s| {
            s.header["tensors"][0]["len"] = json!(u64::MAX)
        }),
        ("extent", |s| s.header["tensors"][0]["len"] = json!(0)),
        ("bytes left over", |s| {
            s.header["tensors"][0]["len"] = json!(12)
        }),
        ("shape", |s| s.header["tensors"][0]["shape"] = json!([2, 0])),
        ("unknown field", |s| {
            s.header["tensors"][0]["scale"] = json!(2)
        }),
        ("unknown field", |s| s.header["compression"] = json!("x")),
    ];
    for (expected, change) in cases {
        let mut fixture = Fixture::new();
        change(&mut fixture.segments[0]);
        let refused = refusal(&fixture.write());
        assert!(refused.contains(expected), "{expected}: {refused}");
    }
}
#[test]
fn cut_files_and_repeated_names_are_refused() {
    let dir = Fixture::new().write();
    let segment = format!("segments/{HEAD}.bin");
    for name in ["index.json", "system_graph.json", &segment] {
        let path = dir.0.join(name);
        let whole = fs::read(&path).unwrap();
        for len in 0..whole.len() {
            fs::write(&path, &whole[..len]).unwrap();
            assert_ne!(refusal(&dir), "accepted", "{name} cut to {len}");
        }
        fs::write(&path, &whole).unwrap();
    }
    assert_eq!(refusal(&dir), "accepted");
    // Lengths that promise too much are refused before anything is reserved.
    fs::write(dir.0.join(&segment), u64::MAX.to_le_bytes()).unwrap();
    assert!(refusal(&dir).contains("too much metadata"));

    let dir = Fixture::new().write_as(|index, _| index["system_graph_sha256"] = json!(hex(b"")));
    let path = dir.0.join("system_graph.json");
    let text = fs::read_to_string(&path).unwrap();
    let twice = text.replacen(r#""op":"scale""#, r#""op":"scale","op":"add""#, 1);
    assert_ne!(text, twice);
    fs::write(&path, &twice).unwrap();
    assert!(
        refusal(&dir).contains("op is given twice"),
        "{}",
        refusal(&dir)
    );
}
#[test]
fn verification_reads_what_opening_does_not() {
    let dir = Fixture::new().write();
    let container = Container::open(&dir.0).unwrap();
    container.verify().unwrap();
    for name in [&format!("segments/{HEAD}.bin"), "words.txt"] {
        let path = dir.0.join(name);
        let whole = fs::read(&path).unwrap();
        let mut damaged = whole.clone();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, &damaged).unwrap();
        // The headers still agree. Only reading everything shows the damage.
        let again = Container::open(&dir.0).unwrap();
        assert!(matches!(again.verify(), Err(Refusal::Digest(at)) if at == path));
        fs::write(&path, &whole).unwrap();
    }
    container.verify().unwrap();
}
#[test]
fn both_digests_of_a_segment_must_match() {
    for field in ["payload_sha256", "segment_sha256"] {
        let dir = Fixture::new().write_as(|index, graph| {
            let program = &mut graph["admission"]["config"]["tensor_rows"];
            index["representations"][HEAD][field] = json!(hex(b"other"));
            program["segments"][HEAD][field] = json!(hex(b"other"));
        });
        let container = Container::open(&dir.0).unwrap();
        let refused = container.verify();
        assert!(matches!(refused, Err(Refusal::Digest(_))), "{field}");
    }
}
#[test]
fn weights_stay_where_they_are() {
    let size = |rows: usize| {
        let mut fixture = Fixture::new();
        let marker = b"weights!".repeat(rows);
        let tensor = &mut fixture.segments[1].header["tensors"][0];
        tensor["shape"] = json!([rows, 2]);
        tensor["len"] = json!(marker.len());
        fixture.segments[1].payload = marker;
        let dir = fixture.write();
        let container = Container::open(&dir.0).unwrap();
        container.verify().unwrap();
        let edits = format!("{:?}", container.model().edits().unwrap());
        assert!(!edits.contains(&format!("{:?}", b"weights!").replace(['[', ']'], "")));
        let mut store = Store::new();
        let commit = declare(&mut store, &[], container.model());
        // The range leads to the bytes in the original file.
        let graph = open(&store, commit);
        let node = graph.get(knotrail_import::tensor_id(HEAD, "w")).unwrap();
        let Some(Part::Tensor(at)) = Part::of(&node) else {
            panic!("not a tensor");
        };
        let file = fs::read(dir.0.join(format!("segments/{HEAD}.bin"))).unwrap();
        let range = at.offset as usize..(at.offset + at.len) as usize;
        assert_eq!(file[range], b"weights!".repeat(rows));
        assert_eq!(at.shape, [rows as u64, 2]);
        store.size().1
    };
    assert_eq!(size(4), size(1 << 17));
}
#[test]
fn a_catalogue_says_what_it_left_alone() {
    let mut fixture = Fixture::new();
    let mut packed = Fixture::new().segments.remove(1);
    packed.key = "model.head@Q8";
    packed.header["representation"] = json!(packed.key);
    fixture.segments.push(packed);
    // Two encodings of one object are fine in a list, but a program that
    // names the tensor could mean either.
    assert!(refusal(&fixture.write()).contains("two tensors named w"));
    let dir = fixture.write_as(|index, graph| {
        without_program(graph);
        graph["components"] = json!([{"num_layers": 1}]);
        index["weight_patches"] = json!("words.txt");
        index["representations"]["model.head@Q8"]["codec"] = json!({"family": "Q8"});
    });
    let container = Container::open(&dir.0).unwrap();
    let model = container.model();
    assert_eq!((model.segments.len(), model.program.is_none()), (3, true));
    let left = Attribute::Text("weight_patches components".into());
    assert_eq!(model.attributes["uninterpreted"], left);
    // The companion file is pinned although it is not read.
    let words = fs::read(dir.0.join("words.txt")).unwrap();
    let companion = Attribute::Resource(knotrail::snapshot::pin(&words), words.len() as u64);
    assert_eq!(model.attributes["weight_patches"], companion);
    let codec = &model.segments[2].attributes["codec"];
    assert_eq!(*codec, Attribute::Text(r#"{"family":"Q8"}"#.into()));
}
#[test]
fn parameters_are_kept_as_they_are() {
    let mut fixture = Fixture::new();
    let op = &mut fixture.nodes[1]["op"];
    op["value"] = json!(-0.0);
    op["whole"] = json!(u64::MAX);
    op["negative"] = json!(-7);
    op["order"] = json!([3, 1, 1]);
    op["flag"] = json!(false);
    let dir = fixture.write();
    let container = Container::open(&dir.0).unwrap();
    let steps = container.model().program.as_ref().unwrap();
    let scale = &steps.operations[1].attributes;
    let Attribute::Float(zero) = scale["value"] else {
        panic!("not a number");
    };
    assert!(zero == 0.0 && zero.is_sign_negative());
    assert_eq!(scale["whole"], Attribute::Uint(u64::MAX));
    assert_eq!(scale["negative"], Attribute::Int(-7));
    assert_eq!(list(&scale["order"]), [3, 1, 1]);
    assert_eq!(scale["flag"], Attribute::Bool(false));
}
#[test]
fn numbers_are_the_nearest_or_refused() {
    // The usual quick way to read this one is off by the last bit.
    const CLOSE: f64 = 0.9856906946328695;
    let mut fixture = Fixture::new();
    fixture.nodes[1]["op"]["value"] = json!(CLOSE);
    let dir = fixture.write_as(|index, graph| {
        let codec = json!({"scale": CLOSE});
        index["representations"][HEAD]["codec"] = codec.clone();
        graph["admission"]["config"]["tensor_rows"]["segments"][HEAD]["codec"] = codec;
    });
    let container = Container::open(&dir.0).unwrap();
    let model = container.model();
    let scale = &model.program.as_ref().unwrap().operations[1].attributes;
    let Attribute::Float(read) = scale["value"] else {
        panic!("not a number");
    };
    assert_eq!(read.to_bits(), CLOSE.to_bits());
    let codec = Attribute::Text(format!(r#"{{"scale":{CLOSE}}}"#));
    assert_eq!(model.segments[1].attributes["codec"], codec);

    // One more than fits. As binary64 it would be another number.
    let (most, more) = (u64::MAX.to_string(), "18446744073709551617");
    let mut fixture = Fixture::new();
    fixture.nodes[1]["op"]["whole"] = json!(u64::MAX);
    let dir = fixture.write();
    assert_eq!(refusal(&dir), "accepted");
    rewrite_graph(&dir, |text| text.replacen(&most, more, 1));
    assert!(
        refusal(&dir).contains("attribute whole"),
        "{}",
        refusal(&dir)
    );
    // With an exponent it says itself that it is not a whole number.
    let dir = fixture.write();
    rewrite_graph(&dir, |text| {
        text.replacen(&most, "1.8446744073709551617e19", 1)
    });
    assert_eq!(refusal(&dir), "accepted");
}
#[test]
fn what_an_object_says_besides_is_not_dropped() {
    let said = |graph: &mut Value| graph["objects"][0]["kind"] = json!("lora_delta");
    let refused = refusal(&Fixture::new().write_as(|_, graph| said(graph)));
    assert!(
        refused.contains("objects.kind next to a program"),
        "{refused}"
    );
    let refused = refusal(&Fixture::new().write_as(|_, graph| {
        graph["objects"][0]["required_decoder"] = json!("zstd");
    }));
    assert!(refused.contains("required_decoder"), "{refused}");
    let dir = Fixture::new().write_as(|_, graph| {
        without_program(graph);
        said(graph);
        graph["objects"][1]["kind"] = json!("lora_delta");
    });
    let container = Container::open(&dir.0).unwrap();
    let left = Attribute::Text("components objects.kind".into());
    assert_eq!(container.model().attributes["uninterpreted"], left);
}
#[test]
fn a_name_given_twice_is_refused_wherever_it_is() {
    let twice = |from: &str, to: &str| {
        let dir = Fixture::new().write();
        rewrite_graph(&dir, |text| text.replacen(from, to, 1));
        refusal(&dir)
    };
    // A reader that takes the first of two would see uses between objects.
    let refused = twice(r#""edges":[]"#, r#""edges":[{"from":"a"}],"edges":[]"#);
    assert!(refused.contains("edges is given twice"), "{refused}");
    let refused = twice(
        r#""id":"model.head""#,
        r#""id":"model.head","kind":1,"kind":2"#,
    );
    assert!(refused.contains("kind is given twice"), "{refused}");
    // Also inside a value that is only kept as text.
    let dir = Fixture::new().write();
    let path = dir.0.join("index.json");
    let text = fs::read_to_string(&path).unwrap();
    let nested = text.replacen(
        r#""model":"example""#,
        r#""model":{"a":[{"b":1,"b":2}]}"#,
        1,
    );
    assert_ne!(text, nested);
    fs::write(&path, nested).unwrap();
    assert!(
        refusal(&dir).contains("b is given twice"),
        "{}",
        refusal(&dir)
    );
}
#[test]
fn an_operation_number_that_its_uses_cannot_carry_is_refused() {
    let numbered = |id: u32| {
        let mut fixture = Fixture::new();
        fixture.nodes[0]["id"] = json!(id);
        fixture.output = id;
        refusal(&fixture.write())
    };
    assert_eq!(numbered((1 << 31) - 1), "accepted");
    let refused = numbered(1 << 31);
    assert!(
        refused.contains("operation 2147483648 is not unique or not valid"),
        "{refused}"
    );
}
#[test]
fn joined_names_do_not_stand_for_other_parts() {
    // Declared as object "model@head" in F32, stored as object "model" in
    // "head@F32". Joined with @ both read the same.
    let mut fixture = Fixture::new();
    fixture.segments[1].key = "model@head@F32";
    fixture.segments[1].header["representation"] = json!("model@head@F32");
    let dir = fixture.write_as(|_, graph| {
        let objects = graph["objects"].as_array_mut().unwrap();
        let object = objects.iter_mut().find(|o| o["id"] == "model").unwrap();
        object["id"] = json!("model@head");
        object["representations"][0]["encoding"] = json!("F32");
    });
    let refused = refusal(&dir);
    assert!(
        refused.contains("model@head@F32 is not declared"),
        "{refused}"
    );
}
#[test]
fn file_names_stay_inside_on_every_system() {
    for name in ["C:graph.json", "graph.json:stream", "a/b", "..", ""] {
        let refused = refusal(&Fixture::new().write_as(|index, _| {
            index["system_graph"] = json!(name);
        }));
        assert!(refused.contains("file name"), "{name}: {refused}");
    }
}
#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_file_is_refused_without_waiting() {
    use std::{process::Command, sync::mpsc, thread, time::Duration};
    let dir = Fixture::new().write();
    let path = dir.0.join(format!("segments/{HEAD}.bin"));
    fs::remove_file(&path).unwrap();
    assert!(Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let (done, wait) = mpsc::channel();
    let root = dir.0.clone();
    thread::spawn(move || done.send(Container::open(root).map(|_| ()).map_err(|e| e.to_string())));
    let refused = wait.recv_timeout(Duration::from_secs(20));
    let refused = refused.expect("opening waits for a writer").unwrap_err();
    assert!(refused.contains("is not a file"), "{refused}");
}
fn list(attribute: &Attribute) -> Vec<u64> {
    match attribute {
        Attribute::Bytes(bytes) => knotrail_import::uints(bytes).unwrap(),
        _ => panic!("not a list"),
    }
}
