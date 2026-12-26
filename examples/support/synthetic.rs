//! A large graph whose rows can be told from their IDs, and how to map it.
use super::support::scatter;
use knotrail::{ordered2::*, snapshot::Error};
use memmap2::Mmap;
use std::{fs::File, io, path::PathBuf};

pub const MAIN: &str = "main";
type Row = Result<Declared, Error>;

pub fn edge(
    id: u64,
    target: u64,
    role: &str,
    properties: &[(&str, Value)],
) -> Result<EdgeDecl, Error> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 0.5,
        body: Body::new(role, 1, properties)?,
    })
}
/// The two targets of a node, which can be the same.
pub fn targets(id: u64, n: u64) -> [u64; 2] {
    [0, 1].map(|k| scatter(2 * (id - 1) + k, n))
}
/// Two uses per node with scattered targets, as in the `evolve` example.
pub fn synthetic(n: u64) -> impl Iterator<Item = Row> {
    (1..=n).map(move |id| {
        let first = 2 * (id - 1) + 1;
        let uses = (first..).zip(targets(id, n));
        let uses = uses.map(|(use_id, target)| edge(use_id, target, "FEEDS", &[]));
        let body = Body::new("Switch", id, &[("value", Value::Int(1))])?;
        Ok((id, body, uses.collect::<Result<_, _>>()?))
    })
}
/// Safety: packs are written once under a new name and never modified, and
/// this process removes them only after its mappings are gone.
pub fn map(path: PathBuf) -> io::Result<Mmap> {
    unsafe { Mmap::map(&File::open(path)?) }
}
