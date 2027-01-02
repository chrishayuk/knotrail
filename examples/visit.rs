//! Everything in a stored graph once: with one read for each occurrence, and with one visit.
//!
//! cargo run --release --all-features --example visit -- 1000000
//!
//! The peak is what the program asked its allocator for, so what is mapped does not count.
#[path = "support/counting.rs"]
mod counting;
#[path = "support/instructions.rs"]
mod instructions;
mod support;
#[path = "support/synthetic.rs"]
mod synthetic;

use knotrail::{ordered2::*, pin, Error, Id, Pin};
use std::{env, fs, path::Path, process, time::Instant};
use support::*;
use synthetic::*;

const MB: f64 = 1e6;
/// What the store may keep in the runs with a limit. Directories get an eighth.
const LIMIT: usize = 32 << 20;

/// Says that both ways met the same.
#[derive(Debug, Default, PartialEq)]
struct Sum(u64, u64);
impl Sum {
    fn add(&mut self, number: u64) {
        self.0 += 1;
        self.1 = self.1.rotate_left(1) ^ number;
    }
}
fn single(g: &Graph<'_>, n: Id) -> Outcome<Sum> {
    let (mut sum, rows) = (Sum::default(), g.rows()?);
    for id in 1..=n {
        sum.add(g.get(id)?.id);
        for one in rows.row(id)?.uses() {
            sum.add(one.target);
        }
    }
    Ok(sum)
}
fn visit(g: &Graph<'_>) -> Outcome<Sum> {
    let mut sum = Sum::default();
    g.visit(0..=Id::MAX, |met| {
        sum.add(match met {
            Visited::Node(node) => node.id,
            Visited::Use(one) => one.target,
        });
        Ok::<_, Error>(())
    })?;
    Ok(sum)
}
fn measure(name: &str, file: &Path, tip: Pin, n: Id) -> Outcome<()> {
    let mut sums = vec![];
    for is_visit in [false, true] {
        let repo = Repository::open(file, Durability::System)?;
        let (start, before) = (Instant::now(), instructions::so_far());
        let live = counting::live();
        counting::take_peak();
        let mut store = match name {
            "mapped" => repo.load_mapped(map)?,
            "now" => repo.load(Verify::Now)?,
            _ => repo.load(Verify::OnRead)?,
        };
        if name == "limited" {
            store.hold_at_most(LIMIT);
        }
        let loaded = start.elapsed();
        let g = Graph::open(&store, tip)?;
        sums.push(if is_visit { visit(&g)? } else { single(&g, n)? });
        let took = instructions::so_far()
            .zip(before)
            .map(|(now, then)| now - then);
        println!(
            "{name} {} load_ms={:.1} all_ms={:.0} million_instructions={:.0} peak_mb={:.1}",
            ["single", "visit"][usize::from(is_visit)],
            loaded.as_secs_f64() * 1e3,
            start.elapsed().as_secs_f64() * 1e3,
            took.map_or(f64::NAN, |n| n as f64 / 1e6),
            (counting::take_peak() - live) as f64 / MB,
        );
    }
    if sums[0] != sums[1] {
        return Err("a visit met something else".into());
    }
    Ok(())
}
fn run() -> Outcome<()> {
    let n = env::args()
        .nth(1)
        .ok_or("the number of occurrences")?
        .parse()?;
    let dir = env::temp_dir().join(format!("knotrail-visit-example-{}", process::id()));
    fs::create_dir(&dir)?;
    let file = dir.join("graph");
    let work = || {
        let mut repo = Repository::create(&file, Durability::System)?;
        let first = load(&Store::new(), pin(b"synthetic"), synthetic(n))?;
        let tip = repo.publish_packed(MAIN, &first, &[])?;
        println!("pack_bytes={}", first.segment().bytes().len());
        drop((first, repo));
        ["now", "mapped", "on_read", "limited"]
            .iter()
            .try_for_each(|name| measure(name, &file, tip, n))
    };
    let done = work();
    fs::remove_dir_all(&dir)?;
    done
}
fn main() {
    finish(run());
}
