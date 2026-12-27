//! The files that can be converted.
use knotrail_old::{journal::Journal, snapshot::Snapshot, Pin};
use knotrail_cli::{checked, hex, read, Result, CAP};
use std::path::Path;

/// How an ordered1 snapshot begins.
const SNAPSHOT: &[u8] = b"QLMCSR01";

/// An ordered1 file.
pub enum Old {
    Snapshot(Vec<u8>),
    Journal(Journal),
}
impl Old {
    pub fn open(file: &str) -> Result<Self> {
        if !Path::new(file).exists() {
            return Err(format!("there is no file {file}"));
        }
        // A journal can be larger than one graph may be.
        if let Some(bytes) = read(file).ok().filter(|b| b.starts_with(SNAPSHOT)) {
            return Ok(Self::Snapshot(bytes));
        }
        Journal::read_only(Path::new(file), CAP)
            .and_then(|journal| journal.head().map(|_| Self::Journal(journal)))
            .map_err(|e| format!("{file} is no ordered1 snapshot or journal that can be read: {e}"))
    }
    /// The root of the last revision.
    pub fn head(&self) -> Result<Pin> {
        match self {
            Self::Snapshot(bytes) => Ok(checked(Snapshot::identify(bytes, CAP))?.root()),
            Self::Journal(journal) => match checked(journal.head())? {
                nothing if nothing == Pin::default() => Err("the journal is empty".into()),
                head => Ok(head),
            },
        }
    }
    /// The bytes of a revision. Opening them compares them with the root.
    pub fn read(&self, root: Pin) -> Result<Vec<u8>> {
        match self {
            Self::Snapshot(bytes) => Ok(bytes.clone()),
            Self::Journal(journal) => {
                let missing = |e| format!("revision {} cannot be read: {e}", hex(root));
                journal.read(root).map_err(missing)
            }
        }
    }
    /// Roots from the first revision to a head. A snapshot has only one, also if
    /// it names a parent.
    pub fn revisions(&self, head: Pin) -> Result<Vec<Pin>> {
        let mut roots = vec![head];
        while let Self::Journal(_) = self {
            let root = roots[roots.len() - 1];
            let bytes = self.read(root)?;
            match checked(Snapshot::open(&bytes, root, CAP))?.parent() {
                parent if parent == Pin::default() => break,
                parent => roots.push(parent),
            }
        }
        roots.reverse();
        Ok(roots)
    }
}
/// A root as it is written down.
pub fn digest(text: &str) -> Result<Pin> {
    let mut pin = Pin::default();
    if text.len() != 2 * pin.len() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "expected a root of 64 hexadecimal digits, not {text}"
        ));
    }
    for (i, byte) in pin.iter_mut().enumerate() {
        *byte = checked(u8::from_str_radix(&text[2 * i..2 * i + 2], 16))?;
    }
    Ok(pin)
}
