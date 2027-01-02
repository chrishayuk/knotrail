//! What it costs to change one use of an occurrence that has many.
//!
//! ```sh
//! cargo run --release --locked --features ordered2 --example long_row -- 1000000
//! ```
use knotrail::{ordered2::*, Id};
use std::time::{Duration, Instant};

const OWNER: Id = 1;
const TARGETS: Id = 1_000;
const FIRST_USE: Id = 1_000_000;
const DEFAULT: usize = 1_000_000;
/// Rows of ordinary length beside it.
const SHORT: [usize; 3] = [1, 8, 64];
const ROUNDS: usize = 5;
/// Short rows are too fast for one edit at a time.
const EDITS: usize = 2_000;

fn body(label: &str) -> Body {
    Body::new(label, OWNER, &[]).expect("a label")
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let long = std::env::args().nth(1).map_or(Ok(DEFAULT), |n| n.parse())?;
    println!("uses | edits in a commit | first, middle, last: microseconds an edit");
    for length in SHORT.into_iter().chain([long]) {
        // Many short rows, or the long one alone.
        let owners = if length == long { 1 } else { EDITS };
        let mut store = Store::new();
        let mut edits: Vec<_> = (0..TARGETS + owners as Id)
            .map(|n| Edit::PutNode(OWNER + n, body("node")))
            .collect();
        let owner = |n: usize| OWNER + TARGETS + n as Id;
        let id = |n: usize, slot: usize| FIRST_USE + (n * length + slot) as Id;
        let edge = |n, slot, weight| EdgeDecl {
            id: id(n, slot),
            target: OWNER + id(n, slot) % TARGETS,
            port: 0,
            weight,
            body: body("uses"),
        };
        for n in 0..owners {
            let row = (0..length).map(|slot| edge(n, slot, 1.0)).collect();
            edits.push(Edit::SetRow(owner(n), row));
        }
        let base = commit(&store, &[], &edits)?.admit(&mut store)?;
        let time = |slot: usize| -> Result<f64, knotrail::Error> {
            let edits: Vec<_> = (0..owners)
                .map(|n| Edit::ReplaceEdge(edge(n, slot, 2.0)))
                .collect();
            let mut times = [Duration::ZERO; ROUNDS];
            for time in &mut times {
                let start = Instant::now();
                std::hint::black_box(commit(&store, &[base], &edits)?);
                *time = start.elapsed();
            }
            times.sort();
            Ok(times[ROUNDS / 2].as_secs_f64() * 1e6 / owners as f64)
        };
        let [first, middle, last] = [time(0)?, time(length / 2)?, time(length - 1)?];
        println!("{length} | {owners} | {first:.1}, {middle:.1}, {last:.1}");
    }
    Ok(())
}
