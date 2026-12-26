//! The graphs in one directory, by name.
use knotrail_cli::{live::Live, Result};
use std::path::PathBuf;

const MAX_NAME: usize = 64;
/// Most operations that one call may take, everything it wakes included.
pub const MOST: u64 = 1 << 20;
/// Most directories below the root, so that a model cannot fill the disk with
/// graphs.
pub const MOST_GRAPHS: usize = 256;
/// Most results that a graph may hold, counted as ticks times operations. Every
/// call reads all of them again, so its time and memory grow with this.
pub const MOST_RESULTS: u64 = 1 << 15;
/// Most names in a list of the graphs that there are.
const MOST_LISTED: usize = 32;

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
    /// Where a new graph goes, unless the directory is full.
    pub fn room(&self, name: &str) -> Result<PathBuf> {
        let path = self.path(name)?;
        let held = std::fs::read_dir(&self.root).map_or(0, Iterator::count);
        if held >= MOST_GRAPHS {
            return Err(format!(
                "there are {held} graphs, and this server keeps at most {MOST_GRAPHS}. Use \
                 one of them, or have somebody delete a directory"
            ));
        }
        Ok(path)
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
    /// The graphs that can be opened, by name. Other things in the directory
    /// are not graphs.
    fn list(&self) -> String {
        let entries = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten();
        let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
        let is_graph = |name: &String| {
            let path = self.path(name).ok().filter(|path| !path.is_symlink());
            path.is_some_and(|path| Live::is_at(&path))
        };
        let mut names: Vec<_> = names.filter(is_graph).collect();
        names.sort();
        let more = names.len().saturating_sub(MOST_LISTED);
        names.truncate(MOST_LISTED);
        match (names.is_empty(), more) {
            (true, _) => "none".into(),
            (false, 0) => names.join(", "),
            (false, more) => format!("{} and {more} more", names.join(", ")),
        }
    }
}
/// Refuse another tick once a call would have to read too much.
pub fn can_grow(live: &Live) -> Result<()> {
    let status = live.status(None)?;
    let ticks = status["ticks"].as_u64().unwrap_or(0);
    let operations = status["operations"].as_array().map_or(0, Vec::len) as u64;
    if (ticks + 1).saturating_mul(operations) > MOST_RESULTS {
        return Err(format!(
            "this graph has {ticks} ticks of {operations} operations. One more would pass \
             the {MOST_RESULTS} results that this server keeps for a graph, so nothing was \
             recorded. Correct or withdraw what is there, or create another graph"
        ));
    }
    Ok(())
}
