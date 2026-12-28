#![cfg(feature = "compute")]
//! What a cause is without a method and without numerical rules.
use knotrail::{compute::*, ordered2::*, pin, Pin};

const EXACT: &str = "Exact";
const FAST: &str = "Fast";
const LIMITS: Options = Options {
    operations: 1 << 10,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};
/// Adds its inputs.
struct Sums;
impl Operations for Sums {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.node.id as f64 + inputs.sum::<f64>())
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
const PINNED: [&str; 2] = [
    "dfe6f9af844598fa84f2c9ecbdbfc473ce50214811149f644d96e12c0234db4d",
    "b74aa2ee75e8b25df1dd2355366118f9e5e79d25fe8aba4cd211b34db76158c4",
];
#[test]
fn causes_without_a_method_or_numerics_are_pinned() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sums, &g, LIMITS).unwrap();
    session.observe(&g, [(3, 1.0)]).unwrap();
    let causes = [3, 4].map(|id| session.cause(0, id).unwrap());
    let hex = causes.map(|pin| pin.iter().map(|b| format!("{b:02x}")).collect::<String>());
    // Saved results are found by these.
    assert_eq!(hex, PINNED);
}
