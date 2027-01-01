//! The way in for measurements of single segments, without a repository.
use super::{Dense, DenseWriter};
use crate::{
    ordered2::{
        segment::{self, Verify},
        store::{ByPin, Objects, Store},
        Commit, Failure,
    },
    Pin,
};
use std::io::Write;

/// Write those objects of a segment `KTSEG003` that `keep` wants in fewer bytes. Returns
/// the pin and length.
pub fn pack(
    bytes: &[u8],
    expected: Pin,
    keep: impl Fn(&[u8]) -> bool,
    out: impl Write,
) -> Result<(Pin, u64), Failure> {
    let mut entries = segment::open(bytes, expected, Verify::OnRead)?;
    entries.sort_unstable_by_key(|e| e.offset);
    let mut writer = DenseWriter::new(out)?;
    for entry in &entries {
        let body = entry.body(bytes);
        if keep(body) {
            writer.put(entry.pin, body)?;
        }
    }
    Ok(writer.finish()?)
}
/// Check every object on so many threads. Returns how many there are.
pub fn verify(bytes: &[u8], expected: Pin, threads: usize) -> Result<usize, Failure> {
    let dense = Dense::open(bytes, expected)?;
    dense.verify(threads)?;
    Ok(dense.len())
}
/// Read objects by their identity.
pub fn read(bytes: &[u8], expected: Pin, ids: &[Pin]) -> Result<Vec<Option<Vec<u8>>>, Failure> {
    let dense = Dense::open(bytes, expected)?;
    ids.iter().map(|id| dense.read(id)).collect()
}
/// Give every object to `each`, holding one block at a time.
pub fn each(bytes: &[u8], expected: Pin, mut each: impl FnMut(Pin, &[u8])) -> Result<(), Failure> {
    let dense = Dense::open(bytes, expected)?;
    dense.each(|id, body| {
        each(id, &body);
        Ok(())
    })
}
/// What a commit takes as changes against what the store has: bytes of all chunks with a base
/// before and after, how many, and bytes and number of all other objects.
pub fn changes(commit: &Commit, store: &Store<'_>) -> Result<[usize; 5], Failure> {
    let segment = commit.segment();
    let entries = segment::open(segment.bytes(), segment.pin(), Verify::OnRead)?;
    let pins: Vec<Pin> = entries.iter().map(|e| e.pin).collect();
    let numbers: ByPin<u32> = (0..).zip(&pins).map(|(n, pin)| (*pin, n)).collect();
    let mut out = [0; 5];
    for entry in &entries {
        let body = entry.body(segment.bytes());
        let base = commit.bases().get(&entry.pin);
        let change = base.and_then(|base| {
            let old = store.get(base).ok()?;
            let change = super::delta::between(old, body, &numbers)?;
            let made = super::delta::apply(old, &change, &|n| pins.get(n).copied());
            assert_eq!(made.as_deref(), Ok(body));
            Some(change.len())
        });
        match change {
            Some(len) => [body.len(), len, 1]
                .into_iter()
                .zip(&mut out)
                .for_each(|(n, o)| *o += n),
            None => {
                out[3] += body.len();
                out[4] += 1;
            }
        }
    }
    Ok(out)
}
