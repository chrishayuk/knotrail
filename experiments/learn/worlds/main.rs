//! Deterministic research fixtures. No training or acceptance policy in the library.
mod costs;
mod discovery;
mod history;
mod reference;

use knotrail::ordered2::{Body, Graph, Value};
use serde_json::{json, Value as Json};
use std::env;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: usize = 4;
type Row = ([u64; WIDTH], u64);
type Cases = Vec<(String, Option<i64>)>;

// A reproducible input stream, independent of std's hash order.
struct Stream(u64);
impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 24
    }
    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

// Each row leaves several hypotheses alive. Only the intersection identifies the source.
fn lesson(slot: usize, start: u64) -> [Row; 2] {
    let mut rows = [([start; WIDTH], start), ([start + 2; WIDTH], start + 2)];
    for (i, (xs, y)) in rows.iter_mut().enumerate() {
        for (j, x) in xs.iter_mut().enumerate() {
            if (slot ^ j) & (1 << i) != 0 {
                *x = *y + 1;
            }
        }
    }
    rows
}

const ALL: u64 = (1 << WIDTH) - 1;
fn constrain(mut mask: u64, (xs, y): &Row) -> u64 {
    for (i, x) in xs.iter().enumerate() {
        if x != y {
            mask &= !(1 << i);
        }
    }
    mask
}
fn learn(rows: &[Row]) -> Option<usize> {
    let mask = rows.iter().fold(ALL, constrain);
    (mask.count_ones() == 1).then(|| mask.trailing_zeros() as usize)
}

fn node(id: u64, label: &str, value: u64) -> Body {
    Body::new(label, id, &[("value", Value::Uint(value))]).unwrap()
}
fn read(graph: &Graph<'_>, id: u64) -> u64 {
    let Some(Value::Uint(value)) = graph.get(id).unwrap().record.get("value") else {
        panic!("invalid fixture")
    };
    value
}
fn hex(pin: knotrail::Pin) -> String {
    pin.iter().map(|x| format!("{x:02x}")).collect()
}

fn science(seed: u64, size: usize) -> Json {
    let mut rng = Stream(seed);
    let [acquire, reuse, promote, inherit, reconsider] = discovery::run(seed);
    let [interfere, retain] = discovery::retention(&mut rng);
    let [identity, reference, transfer] = reference::run(&mut rng, size);
    let [preserve, replay] = history::run(&mut rng);
    let results = [
        ("ACQUIRE", acquire),
        ("REUSE", reuse),
        ("PROMOTE", promote),
        ("INHERIT", inherit),
        ("INTERFERE", interfere),
        ("RETAIN", retain),
        ("RECONSIDER", reconsider),
        ("IDENTITY", identity),
        ("REFERENCE", reference),
        ("PRESERVE", preserve),
        ("REPLAY", replay),
        ("TRANSFER", transfer),
    ];
    let worlds: Vec<_> = results
        .into_iter()
        .enumerate()
        .map(|(i, (name, result))| {
            let id = format!("LEARN-BENCH-{:03}", i + 1);
            json!({"id":id,"name":name,"result":result})
        })
        .collect();
    json!({"protocol":1,"seed":seed,"worlds":worlds})
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let output = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => science(167, 1024),
        ["science", seed, size] => {
            let n = size.parse()?;
            if !(8..=100_000).contains(&n) {
                return Err("expected 8..100000 consumers".into());
            }
            science(seed.parse()?, n)
        }
        ["resume", path, pin] => costs::resume(path.as_ref(), pin)?,
        ["cost", scale, path] => costs::measure(scale, path.as_ref())?,
        _ => return Err(
            "native [science SEED NODES | cost small|medium|large NEW_DIRECTORY | resume DIR PIN]"
                .into(),
        ),
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_histories_repeat_exactly() {
        for seed in 0..16 {
            let a = science(seed, 24);
            assert_eq!(a, science(seed, 24), "seed {seed}");
            assert_eq!(a["worlds"].as_array().unwrap().len(), 12);
        }
    }

    #[test]
    fn contradictory_and_incomplete_observations_cannot_justify_a_slot() {
        for slot in 0..WIDTH {
            let rows = lesson(slot, 17);
            assert_eq!(learn(&[]), None);
            assert_eq!(learn(&rows[..1]), None);
            assert_eq!(learn(&[rows[0], rows[0]]), None);
            assert_eq!(learn(&[rows[1], rows[0]]), Some(slot));
            let mut conflict = rows.to_vec();
            conflict.push(([7; WIDTH], 9));
            assert_eq!(learn(&conflict), None);
        }
    }
}
