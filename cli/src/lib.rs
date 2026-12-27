//! What the command line shares with Knotrail Workbench. This is not a
//! supported interface. Use the `knotrail` crate.
#![forbid(unsafe_code)]
#[doc(hidden)]
pub mod answer;
#[doc(hidden)]
pub mod change;
#[doc(hidden)]
pub mod kind;
#[doc(hidden)]
pub mod live;
#[doc(hidden)]
pub mod reach;
#[doc(hidden)]
pub mod repository;

use knotrail::Pin;
use std::{fmt::Display, fs::File, io::Read};

/// The version of the JSON on standard output.
#[doc(hidden)]
pub const FORMAT: u32 = 1;
#[doc(hidden)]
pub const CAP: usize = 64 << 20;

#[doc(hidden)]
pub type Result<T> = std::result::Result<T, String>;
#[doc(hidden)]
pub fn checked<T, E: Display>(x: std::result::Result<T, E>) -> Result<T> {
    x.map_err(|e| e.to_string())
}
#[doc(hidden)]
pub fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}

#[doc(hidden)]
pub fn read(path: &str) -> Result<Vec<u8>> {
    let f = checked(File::open(path))?;
    let info = checked(f.metadata())?;
    if !info.is_file() || info.len() > CAP as u64 {
        return Err("expected a regular file up to 64 MiB".into());
    }
    let mut bytes = vec![];
    checked(f.take(CAP as u64 + 1).read_to_end(&mut bytes))?;
    if bytes.len() > CAP {
        return Err("file exceeds cap".into());
    }
    Ok(bytes)
}
