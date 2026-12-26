//! Import a container and print what it is. Pass --verify to read all weights.
//!
//! cargo run -p knotrail-vindex3 --example inspect -- DIRECTORY [--verify] [--rows]
use knotrail::ordered2::{commit, Graph, Store};
use knotrail_import::{names::role, Imported};
use knotrail_vindex3::Container;
use std::{collections::BTreeMap, error::Error, time::Instant};

const VERIFY: &str = "--verify";
/// Print the ordered operands of every operation, for comparing elsewhere.
const ROWS: &str = "--rows";

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let directory = args.next().ok_or("expected a directory")?;
    let options: Vec<String> = args.collect();
    if options
        .iter()
        .any(|option| option != VERIFY && option != ROWS)
    {
        return Err("expected --verify or --rows".into());
    }
    let asked = |name| options.iter().any(|option| option == name);
    let start = Instant::now();
    let container = Container::open(directory)?;
    let model = container.model();
    let mut store = Store::new();
    let fault = |e| format!("{e:?}");
    let first = commit(&store, &[], &model.edits()?).map_err(fault)?;
    let first = first.admit(&mut store).map_err(fault)?;
    let graph = Graph::open(&store, first).map_err(fault)?;
    let took = start.elapsed();

    let mut uses = BTreeMap::<_, usize>::new();
    for node in graph.nodes().map_err(fault)? {
        let row = graph.row(node.id).map_err(fault)?;
        for edge in row.uses() {
            *uses.entry(edge.record.label).or_default() += 1;
        }
        let operands = row.uses().iter();
        let operands = operands.filter(|edge| edge.record.label == role::DEPENDS_ON);
        let operands: Vec<_> = operands.map(|edge| edge.target).collect();
        if asked(ROWS) && !operands.is_empty() {
            println!("{} {operands:?}", node.id);
        }
    }
    let imported = Imported::open(&graph).map_err(fault)?;
    match imported.program {
        Some(program) => println!("declared program, contract {}", program.contract),
        None => println!("catalogue only: this container declares no operations"),
    }
    let outside: u64 = model.segments.iter().map(|segment| segment.len).sum();
    let operations = model.program.as_ref().map_or(0, |p| p.operations.len());
    println!("operations {operations}, tensors {}", model.tensors.len());
    println!("uses {uses:?}");
    println!(
        "graph {} bytes, weights left in place {outside} bytes",
        store.size().1
    );
    println!(
        "state {}",
        graph.state().map(|b| format!("{b:02x}")).concat()
    );
    if let Some(left) = model.attributes.get("uninterpreted") {
        println!("not interpreted: {left:?}");
    }
    println!("read in {:.1} ms", took.as_secs_f64() * 1e3);
    if asked(VERIFY) {
        container.verify()?;
        println!("all weights match their digests");
    }
    Ok(())
}
