//! The way in for measurements while no repository writes this form. It goes away when one
//! does.
use super::{Dense, DenseWriter};
use crate::{
    ordered2::{
        segment::{self, Verify},
        Failure,
    },
    Error, Pin,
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
pub fn verify(bytes: &[u8], expected: Pin, threads: usize) -> Result<usize, Error> {
    let dense = Dense::open(bytes, expected, Verify::OnRead)?;
    dense.verify(threads)?;
    Ok(dense.len())
}
/// Read objects by their identity.
pub fn read(bytes: &[u8], expected: Pin, ids: &[Pin]) -> Result<Vec<Option<Vec<u8>>>, Error> {
    let dense = Dense::open(bytes, expected, Verify::OnRead)?;
    ids.iter().map(|id| dense.read(id)).collect()
}
/// Give every object to `each`, holding one block at a time.
pub fn each(bytes: &[u8], expected: Pin, mut each: impl FnMut(Pin, &[u8])) -> Result<(), Error> {
    let dense = Dense::open(bytes, expected, Verify::OnRead)?;
    dense.each(|id, body| {
        each(id, &body);
        Ok(())
    })
}
