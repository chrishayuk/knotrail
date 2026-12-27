//! What a disk may hold after the power fails. **This is a simulation.** No power
//! is cut and no device is asked anything. It takes the calls that a thread made
//! ([`Trace`]) and works out which files could be found afterwards.
//!
//! # The model
//!
//! - The power can fail after any call.
//! - A write, a new length and a change of a name count as separate things. Each
//!   that is not safe yet is there afterwards or not, whatever came later. So
//!   they can arrive in any order.
//! - A sync of a file makes its bytes and its length safe, and **not its name**.
//!   A sync of the directory makes all names in it safe, and no bytes.
//! - After renaming, the file has the old name, the new one, or both.
//! - A write arrives in sectors of 512 bytes, each complete or not at all.
//! - Where a file grew, its new length can be there without the bytes. Then there
//!   are zeros, or what the latest or the first file held that had the same name
//!   and was removed or cut, such as an older log.
//! - All calls up to a moment and nothing after it is always one of the states, as
//!   a file system with a journal most often leaves it.
//!
//! How far a sync goes depends on the [`Device`]. With `KeepsSynced` any sync
//! makes things safe. With `HasCache` an ordinary sync only brings them to the
//! cache of the device, which can lose any of it. `F_FULLFSYNC` empties the whole
//! cache, so it makes safe all that any file or directory had synced before. That
//! is how Apple describes macOS. `F_BARRIERFSYNC` is taken for an ordinary sync,
//! although it promises an order too. Linux empties the cache with each sync, so
//! there both devices are the same.
//!
//! # What it does not model
//!
//! - **A second loss of power, while a program repairs what the first one left.**
//!   The tests let only one repair run to its end.
//! - A device that says that its cache is empty when it is not.
//! - Sectors that are torn, that can no longer be read, or that hold something
//!   that nobody wrote there. Damage to what was safe, such as a neighbour in the
//!   same block of flash. Bytes of a removed file that had another name.
//! - What a file system adds by itself, and one that is lost as a whole.
//! - A disk that is full, two directories, and several processes that write.
//! - All combinations. Of more than six things that are not safe only some are
//!   tried.
use super::calls::trace::{Files, Inode, Op, Reach, Synced, Trace};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashSet},
    hash::{Hash, Hasher},
    rc::Rc,
};

const SECTOR: usize = 512;
/// All subsets are tried of so many things, and a choice of more.
const FEW: usize = 6;
/// Of more things than this only some are tried alone and as the only one missing.
const MANY: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    KeepsSynced,
    HasCache,
}
/// One way in which the disk can be found.
pub struct State {
    pub files: Files,
    /// How many steps the caller knew to be done.
    pub done: usize,
    /// For a message: when it was, and what was lost.
    pub story: String,
}
/// How much of a write arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    All,
    Nothing,
    /// The file got its length and not the bytes.
    Length(Fill),
    /// Which sectors, and what is in the rest if the length came too.
    Sectors(Vec<bool>, Option<Fill>),
    /// Of a new name: the old one is still there as well.
    Both,
}
/// What is found where a file grew and no bytes arrived: those of a file that is
/// gone, or zeros where that is not given or was shorter.
type Fill = Option<Rc<Vec<u8>>>;
fn sectors(at: usize, len: usize) -> usize {
    match len {
        0 => 0,
        _ => (at + len - 1) / SECTOR - at / SECTOR + 1,
    }
}
fn grow(bytes: &mut Vec<u8>, len: usize, fill: &Fill) {
    let old = fill.as_ref().map_or(&[][..], |old| &old[..]);
    if bytes.len() < len {
        let old = old.get(bytes.len()..old.len().min(len));
        bytes.extend(old.unwrap_or_default());
        bytes.resize(len, 0);
    }
}
fn write(file: &mut Vec<u8>, at: usize, bytes: &[u8], part: &Part) {
    let end = at + bytes.len();
    match part {
        Part::Nothing => {}
        Part::Length(fill) => grow(file, end, fill),
        Part::All | Part::Both => {
            grow(file, end, &None);
            file[at..end].copy_from_slice(bytes);
        }
        Part::Sectors(arrived, rest) => {
            let fill = rest.as_ref().unwrap_or(&None);
            for (n, _) in arrived.iter().enumerate().filter(|(_, arrived)| **arrived) {
                let sector = (at / SECTOR + n) * SECTOR;
                let (from, to) = (sector.max(at), (sector + SECTOR).min(end));
                grow(file, to, fill);
                file[from..to].copy_from_slice(&bytes[from - at..to - at]);
            }
            if rest.is_some() {
                grow(file, end, fill);
            }
        }
    }
}
/// Do a call to the files, or a part of it.
fn apply(files: &mut Files, op: &Op, part: &Part) {
    if *part == Part::Nothing {
        return;
    }
    let mut bytes_of = |inode: &Inode, change: &mut dyn FnMut(&mut Vec<u8>)| {
        change(Rc::make_mut(files.bytes.entry(*inode).or_default()));
    };
    match op {
        Op::Write { inode, at, bytes } => {
            bytes_of(inode, &mut |file| write(file, *at, bytes, part));
        }
        Op::Length { inode, len } => bytes_of(inode, &mut |file| file.resize(*len, 0)),
        Op::Create { name, inode } | Op::Link { name, inode } => {
            files.names.insert(name.clone(), *inode);
        }
        Op::Unlink { name } => _ = files.names.remove(name),
        // Without the name before, the new one has no file either.
        Op::Rename { from, to } => {
            if let Some(inode) = files.names.get(from).copied() {
                files.names.insert(to.clone(), inode);
                if *part != Part::Both {
                    files.names.remove(from);
                }
            }
        }
        Op::Sync { .. } | Op::Done => {}
    }
}
/// What a sync has to be of to make this safe. None for what changes nothing.
fn needs(op: &Op) -> Option<Synced> {
    match op {
        Op::Write { inode, .. } | Op::Length { inode, .. } => Some(Synced::File(*inode)),
        Op::Create { .. } | Op::Link { .. } | Op::Unlink { .. } | Op::Rename { .. } => {
            Some(Synced::Names)
        }
        Op::Sync { .. } | Op::Done => None,
    }
}
/// Names of files in the order in which they were seen, for messages.
fn told(op: &Op) -> String {
    match op {
        Op::Write { inode, at, bytes } => format!("write {} at {at} to {inode}", bytes.len()),
        other => format!("{other:?}"),
    }
}

struct Waiting<'a> {
    op: &'a Op,
    /// What may be found where this write should have made the file longer. Zeros
    /// first, then files that had the same name: the latest one and the first.
    fills: Vec<Fill>,
    /// Synced, and only in the cache of the device.
    is_cached: bool,
}
/// The files with every call done. If they are not what is really there, the
/// trace misses something.
pub fn all_done(trace: &Trace) -> Files {
    let mut files = trace.before.clone();
    let ops = trace.ops.iter();
    ops.for_each(|op| apply(&mut files, op, &Part::All));
    files
}
/// Go through the calls and show every state that the disk may be in, each once.
/// `more` random choices are added wherever there are too many to try them all.
/// Without `has_old`, new parts of a file never show what a removed one held. Stops
/// at the first error.
pub fn each_state<E>(
    trace: &Trace,
    device: Device,
    has_old: bool,
    more: usize,
    mut see: impl FnMut(State) -> Result<(), E>,
) -> Result<(), E> {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (mut safe, mut waiting) = (trace.before.clone(), Vec::<Waiting<'_>>::new());
    let (mut seen, mut done) = (HashSet::new(), 0);
    let mut gone = Gone::new(trace);
    for (at, op) in trace.ops.iter().enumerate() {
        gone.follow(op);
        match op {
            Op::Done => done += 1,
            Op::Sync { what, reach } => {
                let empties = *reach == Reach::Medium || device == Device::KeepsSynced;
                waiting.retain_mut(|one| {
                    one.is_cached |= needs(one.op) == Some(*what);
                    let is_safe = one.is_cached && empties;
                    if is_safe {
                        apply(&mut safe, one.op, &Part::All);
                    }
                    !is_safe
                });
            }
            op => waiting.push(Waiting {
                op,
                fills: match has_old {
                    true => gone.fills(op),
                    false => vec![None],
                },
                is_cached: false,
            }),
        }
        for parts in choices(&waiting, more, &mut random) {
            let mut files = safe.clone();
            for (one, part) in waiting.iter().zip(&parts) {
                apply(&mut files, one.op, part);
            }
            let mut hasher = DefaultHasher::new();
            (files.content(), done).hash(&mut hasher);
            if seen.insert(hasher.finish()) {
                let story = story(at, op, &waiting, &parts);
                see(State { files, done, story })?;
            }
        }
    }
    Ok(())
}
/// The content of files that were removed or cut, by the name that they had.
struct Gone {
    /// With every call done.
    now: Files,
    names: BTreeMap<Inode, String>,
    old: BTreeMap<String, Vec<Rc<Vec<u8>>>>,
}
impl Gone {
    fn new(trace: &Trace) -> Self {
        let names = trace.before.names.iter();
        Self {
            now: trace.before.clone(),
            names: names.map(|(name, inode)| (*inode, name.clone())).collect(),
            old: BTreeMap::new(),
        }
    }
    fn follow(&mut self, op: &Op) {
        let lost = match op {
            Op::Create { name, inode } => {
                self.names.insert(*inode, name.clone());
                None
            }
            Op::Unlink { name } => self.now.names.get(name).copied(),
            Op::Length { inode, len } => {
                let bytes = self.now.bytes.get(inode);
                bytes.is_some_and(|b| b.len() > *len).then_some(*inode)
            }
            _ => None,
        };
        if let Some((inode, bytes)) = lost.and_then(|n| Some((n, self.now.bytes.get(&n)?))) {
            let old = self.old.entry(self.names[&inode].clone()).or_default();
            old.push(bytes.clone());
        }
        apply(&mut self.now, op, &Part::All);
    }
    fn fills(&self, op: &Op) -> Vec<Fill> {
        let mut out = vec![None];
        if let Op::Write { inode, .. } = op {
            let old = self.names.get(inode).and_then(|name| self.old.get(name));
            let old = old.map_or(&[][..], |old| &old[..]);
            out.extend(old.last().cloned().map(Some));
            if old.len() > 1 {
                out.push(old.first().cloned());
            }
        }
        out
    }
}
fn story(at: usize, op: &Op, waiting: &[Waiting<'_>], parts: &[Part]) -> String {
    let lost = waiting.iter().zip(parts);
    let lost = lost.filter(|(_, part)| **part != Part::All);
    let lost = lost.map(|(one, part)| match part {
        Part::Nothing => told(one.op),
        Part::Length(fill) => {
            let what = fill.as_ref().map_or("zeros", |_| "an older file");
            format!("{}, with {what} instead", told(one.op))
        }
        Part::Sectors(arrived, rest) => {
            let what = rest.as_ref().map(|fill| fill.is_some());
            format!("{} but {arrived:?}, older bytes: {what:?}", told(one.op))
        }
        part => format!("{} but {part:?}", told(one.op)),
    });
    let lost: Vec<_> = lost.collect();
    format!("after call {at}, {}, without {lost:#?}", told(op))
}
/// What arrives of all that is not safe.
fn choices(waiting: &[Waiting<'_>], more: usize, random: &mut Random) -> Vec<Vec<Part>> {
    let n = waiting.len();
    let whole = |arrives: &dyn Fn(usize) -> bool| -> Vec<Part> {
        let part = |i| match arrives(i) {
            true => Part::All,
            false => Part::Nothing,
        };
        (0..n).map(part).collect()
    };
    // A file system with a journal most often keeps all calls up to some moment.
    let mut out: Vec<_> = (0..=n).map(|len| whole(&|i| i < len)).collect();
    if n <= FEW {
        out.extend((0..1 << n).map(|mask: u32| whole(&|i| mask >> i & 1 == 1)));
    } else {
        for one in 0..n {
            if n <= MANY || random.draw() % (n as u64) < MANY as u64 {
                out.extend([whole(&|i| i == one), whole(&|i| i != one)]);
            }
        }
        for _ in 0..more {
            let mask: Vec<_> = (0..n).map(|_| random.coin()).collect();
            out.push(whole(&|i| mask[i]));
        }
    }
    let torn: Vec<_> = out.iter().flat_map(|parts| tear(waiting, parts)).collect();
    let both: Vec<_> = out.iter().filter_map(|p| keep_names(waiting, p)).collect();
    out.extend(torn.into_iter().chain(both));
    // Every file as long as it should be, and nothing in what is new.
    for age in 0..waiting.iter().map(|one| one.fills.len()).max().unwrap_or(0) {
        let empty = |one: &Waiting<'_>| match one.op {
            Op::Write { .. } => Part::Length(one.fills.get(age).unwrap_or(&None).clone()),
            _ => Part::All,
        };
        out.push(waiting.iter().map(empty).collect());
    }
    // Any write can be torn, and not only the last one.
    for _ in 0..more {
        let one = |one: &Waiting<'_>| match one.op {
            Op::Write { at, bytes, .. } => {
                let arrived = (0..sectors(*at, bytes.len())).map(|_| random.coin());
                let arrived = arrived.collect();
                let fill = random.draw() as usize % (one.fills.len() + 1);
                Part::Sectors(arrived, one.fills.get(fill).cloned())
            }
            _ if random.coin() => Part::All,
            _ => Part::Nothing,
        };
        out.push(waiting.iter().map(one).collect());
    }
    out
}
/// The same with every file that got a new name under its old one too.
fn keep_names(waiting: &[Waiting<'_>], parts: &[Part]) -> Option<Vec<Part>> {
    let mut parts = parts.to_vec();
    let mut is_other = false;
    for (one, part) in waiting.iter().zip(&mut parts) {
        if matches!(one.op, Op::Rename { .. }) && *part == Part::All {
            *part = Part::Both;
            is_other = true;
        }
    }
    is_other.then_some(parts)
}
/// The same with the last write torn in several places.
fn tear(waiting: &[Waiting<'_>], parts: &[Part]) -> Vec<Vec<Part>> {
    let last = waiting.iter().zip(parts).enumerate().rev();
    let mut writes = last.filter_map(|(i, (one, part))| match one.op {
        Op::Write { at, bytes, .. } if *part == Part::All => Some((i, sectors(*at, bytes.len()))),
        _ => None,
    });
    let Some((i, n)) = writes.next() else {
        return vec![];
    };
    let first = |len| Part::Sectors((0..n).map(|sector| sector < len).collect(), None);
    let mut torn: Vec<_> = waiting[i].fills.iter().cloned().map(Part::Length).collect();
    torn.extend([1, n / 2, n - 1].map(first));
    let with = |part| {
        let mut parts = parts.to_vec();
        parts[i] = part;
        parts
    };
    torn.into_iter().map(with).collect()
}
/// The same numbers each time.
struct Random(u64);
impl Random {
    fn draw(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 16
    }
    fn coin(&mut self) -> bool {
        self.draw() % 2 == 1
    }
}
