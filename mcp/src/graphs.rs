//! The graphs in one directory, by name.
use knotrail_cli::{live::Live, Result};
use std::path::PathBuf;

const MAX_NAME: usize = 64;
/// Most operations that one call may take, everything it wakes included.
pub const MOST: u64 = 1 << 20;

pub struct Graphs {
    root: PathBuf,
}
impl Graphs {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
    /// Where a graph is. A name can only lead to a place directly below the
    /// root, because it comes from a model that may have read anything.
    pub fn path(&self, name: &str) -> Result<PathBuf> {
        let is_plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b);
        let is_fit = (1..=MAX_NAME).contains(&name.len()) && name.bytes().all(is_plain);
        if !is_fit {
            return Err(format!(
                "the name of a graph has 1 to {MAX_NAME} lowercase letters, digits, hyphens \
                 and underscores"
            ));
        }
        Ok(self.root.join(name))
    }
    pub fn open(&self, name: &str) -> Result<Live> {
        let path = self.path(name)?;
        // A link could lead anywhere.
        if path.is_symlink() || !path.is_dir() {
            return Err(format!(
                "there is no graph {name}, so graph_create has not succeeded. Known: {}",
                self.list()
            ));
        }
        let mut live = Live::resume(&path)?;
        live.allow(MOST);
        Ok(live)
    }
    fn list(&self) -> String {
        let entries = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten();
        let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
        let mut names: Vec<_> = names.filter(|name| self.path(name).is_ok()).collect();
        names.sort();
        match names.is_empty() {
            true => "none".into(),
            false => names.join(", "),
        }
    }
}
