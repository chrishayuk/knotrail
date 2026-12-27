//! What the program that writes files with an older release and the test
//! that takes them up have to agree on. Only the standard library is used,
//! so both can build it.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where the files are. Both sides are given it.
pub const ROOT: &str = "KNOTRAIL_OLD_FILES";
pub const SEEDS: &str = "KNOTRAIL_OLD_SEEDS";
pub const DEFAULT_SEEDS: u64 = 50;
/// The length of each history. The older release makes the first half.
pub const STEPS: u64 = 30;
pub const GRAPH: &str = "graph";
pub const RESULTS: &str = "results";
const META: &str = "meta";
pub const MAIN: &str = "main";
pub const BASE: &str = "base";
pub const LEARNED: &str = "learned";
pub const SAVED: &str = "saved";
/// Room of the archive, by seed.
pub const ROOMS: [u64; 3] = [0, 48, 1 << 20];
const MALFORMED: &str = "the notes of the older release cannot be read";

pub fn session_dir(root: &Path, seed: u64) -> PathBuf {
    root.join(format!("session-{seed}"))
}
pub fn evolution_dir(root: &Path, seed: u64) -> PathBuf {
    root.join(format!("evolution-{seed}"))
}
pub fn room(seed: u64) -> u64 {
    ROOMS[(seed % ROOMS.len() as u64) as usize]
}
pub fn hex(pin: &[u8; 32]) -> String {
    pin.iter().map(|byte| format!("{byte:02x}")).collect()
}
/// What the older release did, for the newer one to check itself against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// Which steps of the first half were accepted.
    pub accepted: Vec<usize>,
    pub ticks: u64,
    /// The commit that is followed, then the first commits.
    pub pins: Vec<String>,
    /// How many learned commits could be published.
    pub published: usize,
}
impl Meta {
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let numbers = |all: &[usize]| {
            let all: Vec<String> = all.iter().map(usize::to_string).collect();
            all.join(" ")
        };
        let lines = [
            numbers(&self.accepted),
            self.ticks.to_string(),
            self.pins.join(" "),
            self.published.to_string(),
        ];
        fs::write(dir.join(META), lines.join("\n"))
    }
    pub fn read(dir: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(dir.join(META))?;
        let malformed = || io::Error::new(io::ErrorKind::InvalidData, MALFORMED);
        let mut lines = text.split('\n');
        let mut line = || lines.next().ok_or_else(malformed);
        let numbers = |line: &str| {
            let all = line.split_whitespace().map(str::parse);
            all.collect::<Result<Vec<usize>, _>>()
                .map_err(|_| malformed())
        };
        Ok(Self {
            accepted: numbers(line()?)?,
            ticks: line()?.parse().map_err(|_| malformed())?,
            pins: line()?.split_whitespace().map(str::to_string).collect(),
            published: line()?.parse().map_err(|_| malformed())?,
        })
    }
}
