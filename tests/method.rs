#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A result is only used again under the method that made it.
use knotrail::{
    compute::*,
    ordered2::*,
    snapshot::{pin, Pin},
};
use std::{
    env, fs, process,
    sync::{Arc, Mutex},
};

const EXACT: &str = "Exact";
const FAST: &str = "Fast";
const LIMITS: Options = Options {
    operations: 1 << 10,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};
/// Adds its inputs. The methods agree here, as they do on paper.
struct Sums {
    /// Names the kernel of all fast operations.
    kernel: Option<&'static str>,
    ran: Mutex<Vec<u64>>,
}
impl Sums {
    fn new(kernel: Option<&'static str>) -> Self {
        let ran = Mutex::default();
        Self { kernel, ran }
    }
}
impl Operations for Sums {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn method(&self, node: &Occurrence<'_>) -> Option<Pin> {
        let kernel = self.kernel.filter(|_| node.record.label == FAST);
        kernel.map(|name| pin(name.as_bytes()))
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        self.ran.lock().unwrap().push(call.node.id);
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.node.id as f64 + inputs.sum::<f64>())
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn encode(&self, v: &f64) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// 1 is exact and read by all. 2 and 3 are fast, 4 reads 2, and 5 reads 1.
fn graph(store: &mut Store<'_>) -> Pin {
    let nodes = [(1, EXACT, None), (2, FAST, Some(1)), (3, FAST, Some(1))];
    let rest = [(4, EXACT, Some(2)), (5, EXACT, Some(1))];
    let mut edits = vec![];
    for (id, label, target) in nodes.into_iter().chain(rest) {
        edits.push(Edit::PutNode(id, Body::new(label, 1, &[]).unwrap()));
        let reads = target.map(|target| EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new("READS", 1, &[]).unwrap(),
        });
        edits.push(Edit::SetRow(id, reads.into_iter().collect()));
    }
    let commit = commit(store, &[], &edits).unwrap();
    commit.admit(store).unwrap()
}
#[test]
fn a_new_kernel_runs_its_own_operations_again_and_what_follows() {
    let dir = env::temp_dir().join(format!("knotrail-method-{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let save = |file: &str, kernel| {
        let archive = Archive::open(&dir.join(file), Bits, 1 << 20).unwrap();
        let mut session = Session::new(Sums::new(kernel), &g, LIMITS).unwrap();
        session.observe(&g, []).unwrap();
        archive.save("main", &session).unwrap();
    };
    let resume = |file: &str, kernel| {
        let archive = Arc::new(Archive::open(&dir.join(file), Bits, 1 << 20).unwrap());
        let resumed = archive.resume("main", Sums::new(kernel), &store, LIMITS);
        let mut session = resumed.unwrap().unwrap();
        session.settle(&g).unwrap();
        let mut ran = session.operations().ran.lock().unwrap().clone();
        ran.sort_unstable();
        let mut cold = Session::new(Sums::new(kernel), &g, LIMITS).unwrap();
        cold.observe(&g, []).unwrap();
        for id in 1..=5 {
            assert_eq!(session.cause(0, id), cold.cause(0, id));
            assert_eq!(session.value(0, id), cold.value(0, id));
        }
        ran
    };
    save("named", Some("layout 1"));
    assert_eq!(resume("named", Some("layout 1")), []);
    // 4 reads a result of the new kernel.
    assert_eq!(resume("named", Some("layout 2")), [2, 3, 4]);
    assert_eq!(resume("named", None), [2, 3, 4]);
    save("nameless", None);
    assert_eq!(resume("nameless", None), []);
    assert_eq!(resume("nameless", Some("layout 1")), [2, 3, 4]);
    fs::remove_dir_all(&dir).unwrap();
}
const EARLIER: [&str; 2] = [
    "86b8d9fc402700e82299535bce552ecfda339e8f2412afbe756a265696c11a98",
    "b953b7dd256529e5b30d53f7f6832ba6eb0a22c5e85bd3383c02900ed749e912",
];
#[test]
fn causes_without_a_method_are_those_of_earlier_versions() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sums::new(None), &g, LIMITS).unwrap();
    session.observe(&g, [(3, 1.0)]).unwrap();
    let causes = [3, 4].map(|id| session.cause(0, id).unwrap());
    let hex = causes.map(|pin| pin.iter().map(|b| format!("{b:02x}")).collect::<String>());
    // As computed by v0.6.1. Archives find results by these.
    assert_eq!(hex, EARLIER);
}
