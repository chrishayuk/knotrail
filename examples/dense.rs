//! Bytes and times of the experimental dense segments, for one segment `KTSEG003` in a file.
//!
//! ```sh
//! cargo run --release --example dense --features dense -- graph.pack
//! ```
use knotrail::{ordered2::dense_lab, pin};
use std::{error::Error, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let file = std::env::args().nth(1).ok_or("name a segment")?;
    let old = std::fs::read(&file)?;
    let count = old.get(8..16).ok_or("too short")?;
    let count = u64::from_le_bytes(count.try_into()?) as usize;
    let id = pin(old.get(..32 + 48 * count).ok_or("too short")?);
    let mut new = vec![];
    let start = Instant::now();
    let (dense, len) = dense_lab::pack(&old, id, |_| true, &mut new)?;
    println!(
        "{count} objects, {} bytes, now {len}, written in {:.2?}",
        old.len(),
        start.elapsed()
    );
    let mut same = 0;
    dense_lab::each(&new, dense, |id, body| same += usize::from(pin(body) == id))?;
    assert_eq!(same, count);
    for threads in [1, 2, 4, 8, 12] {
        let start = Instant::now();
        dense_lab::verify(&new, dense, threads)?;
        println!(
            "every digest compared on {threads} threads in {:.2?}",
            start.elapsed()
        );
    }
    // The maps R and E can be made again from the other two.
    let is_derived = |body: &[u8]| body.starts_with(b"KTR2TR") || body.starts_with(b"KTR2TE");
    let (_, len) = dense_lab::pack(&old, id, |body| !is_derived(body), std::io::sink())?;
    println!("{len} bytes without the derived maps");
    let ids: Vec<_> = (0..1000)
        .map(|i| 32 + 48 * (i * 7919 % count))
        .map(|at| old[at..at + 32].try_into())
        .collect::<Result<_, _>>()?;
    let start = Instant::now();
    dense_lab::read(&new, dense, &[])?;
    let open = start.elapsed();
    let start = Instant::now();
    dense_lab::read(&new, dense, &ids)?;
    println!(
        "opened in {open:.2?}, then {:.2?} for each of 1000 objects",
        (start.elapsed() - open) / 1000
    );
    Ok(())
}
