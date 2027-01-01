//! The uses of a graph that is built, sorted in a file if they are too many for memory.
//!
//! Both indexes need all uses in another order than that in which they arrive. Here they
//! are sorted in runs of a size that the caller sets, which go to a file without a name,
//! and are merged when they are read. Each block of it is compared with its digest then, so
//! that a disk that returns something else ends the work and gives no wrong index.
use super::{
    assemble::{self, covers, Use},
    schema::{edge_key, use_key, Derived, Map},
    store::Sink,
    tree::MapBuilder,
};
use crate::{pin, Error, Id, Pin};
use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    mem, slice,
};

/// What is written and read at once. Of every run one block is in memory while they are
/// merged.
const BLOCK: usize = 256 << 10;
const WORD: usize = size_of::<u64>();
/// The smallest limit that is of use.
const LEAST: usize = BLOCK;

/// Where to sort, and with how much memory. The file is only made if it is needed.
pub(crate) struct Spill<'m> {
    make: Box<dyn Fn() -> io::Result<File> + 'm>,
    most: usize,
    file: Option<File>,
    end: u64,
    /// The first error. What builds a graph cannot return it, and says
    /// [`Error::Incomplete`] instead.
    failed: RefCell<Option<io::Error>>,
}
struct Block {
    at: u64,
    length: usize,
    pin: Pin,
}
/// Entries in ascending order.
type Run = Vec<Block>;

impl<'m> Spill<'m> {
    /// `make` gives an empty file for reading and writing. `memory` is in bytes.
    pub fn new(memory: usize, make: impl Fn() -> io::Result<File> + 'm) -> Self {
        Self {
            make: Box::new(make),
            most: memory.max(LEAST) / size_of::<Use>(),
            file: None,
            end: 0,
            failed: RefCell::new(None),
        }
    }
    /// What went wrong with the file, if anything did.
    pub fn finish(self) -> io::Result<()> {
        self.failed.into_inner().map_or(Ok(()), Err)
    }
    fn keep<T>(&self, done: io::Result<T>) -> Result<T, Error> {
        done.map_err(|e| {
            self.failed.borrow_mut().get_or_insert(e);
            Error::Incomplete
        })
    }
    fn write<const W: usize>(
        &mut self,
        entries: impl Iterator<Item = [u64; W]>,
    ) -> Result<Run, Error> {
        let (mut run, mut bytes) = (vec![], Vec::with_capacity(BLOCK));
        let mut entries = entries.peekable();
        while let Some(entry) = entries.next() {
            bytes.extend(entry.iter().flat_map(|word| word.to_le_bytes()));
            if entries.peek().is_none() || bytes.len() + W * WORD > BLOCK {
                let added = self.add(&bytes);
                run.push(self.keep(added)?);
                bytes.clear();
            }
        }
        Ok(run)
    }
    fn add(&mut self, bytes: &[u8]) -> io::Result<Block> {
        if self.file.is_none() {
            self.file = Some((self.make)()?);
        }
        let mut file = self.file.as_ref().expect("made above");
        let block = Block {
            at: self.end,
            length: bytes.len(),
            pin: pin(bytes),
        };
        file.seek(SeekFrom::Start(block.at))?;
        file.write_all(bytes)?;
        self.end += bytes.len() as u64;
        Ok(block)
    }
    fn read(&self, block: &Block, into: &mut Vec<u8>) -> io::Result<()> {
        let mut file = self.file.as_ref().expect("a block is in it");
        into.resize(block.length, 0);
        file.seek(SeekFrom::Start(block.at))?;
        file.read_exact(into)?;
        if pin(into) != block.pin {
            let what = "a temporary file did not return what was written to it";
            return Err(io::Error::new(io::ErrorKind::InvalidData, what));
        }
        Ok(())
    }
}
/// The entries of one run, with one block in memory.
struct Entries<'r, const W: usize> {
    blocks: slice::Iter<'r, Block>,
    bytes: Vec<u8>,
    at: usize,
}
impl<'r, const W: usize> Entries<'r, W> {
    fn new(run: &'r Run) -> Self {
        Self {
            blocks: run.iter(),
            bytes: vec![],
            at: 0,
        }
    }
    fn next(&mut self, spill: &Spill<'_>) -> Result<Option<[u64; W]>, Error> {
        if self.at == self.bytes.len() {
            let Some(block) = self.blocks.next() else {
                return Ok(None);
            };
            spill.keep(spill.read(block, &mut self.bytes))?;
            self.at = 0;
        }
        let mut entry = [0; W];
        for word in &mut entry {
            let bytes = self.bytes[self.at..].first_chunk().expect("whole entries");
            *word = u64::from_le_bytes(*bytes);
            self.at += WORD;
        }
        Ok(Some(entry))
    }
}
/// All runs as one.
struct Merged<'r, const W: usize> {
    runs: Vec<Entries<'r, W>>,
    next: BinaryHeap<Reverse<([u64; W], usize)>>,
}
impl<'r, const W: usize> Merged<'r, W> {
    fn new(runs: &'r [Run], spill: &Spill<'_>) -> Result<Self, Error> {
        let mut runs: Vec<_> = runs.iter().map(Entries::new).collect();
        let mut next = BinaryHeap::with_capacity(runs.len());
        for (n, run) in runs.iter_mut().enumerate() {
            next.extend(run.next(spill)?.map(|entry| Reverse((entry, n))));
        }
        Ok(Self { runs, next })
    }
    fn next(&mut self, spill: &Spill<'_>) -> Result<Option<[u64; W]>, Error> {
        let Some(mut top) = self.next.peek_mut() else {
            return Ok(None);
        };
        let Reverse((entry, n)) = *top;
        match self.runs[n].next(spill)? {
            Some(after) => *top = Reverse((after, n)),
            None => _ = std::collections::binary_heap::PeekMut::pop(top),
        }
        Ok(Some(entry))
    }
}
/// The uses of one graph, and the occurrences that it declares, on their way through a file.
pub(crate) struct Sorted<'s, 'm> {
    spill: &'s mut Spill<'m>,
    held: Vec<Use>,
    /// By target, owner and edge, and by edge and owner.
    targets: Vec<Run>,
    edges: Vec<Run>,
    ids: Vec<Id>,
    /// All of them together are one run, since they arrive in order.
    declared: Run,
}
impl<'s, 'm> Sorted<'s, 'm> {
    pub fn new(spill: &'s mut Spill<'m>) -> Self {
        Self {
            spill,
            held: vec![],
            targets: vec![],
            edges: vec![],
            ids: vec![],
            declared: vec![],
        }
    }
    /// Add an occurrence. Whoever builds the graph sees to it that they ascend.
    pub fn declare(&mut self, id: Id) -> Result<(), Error> {
        self.ids.push(id);
        if self.ids.len() == BLOCK / WORD {
            self.put_ids()?;
        }
        Ok(())
    }
    fn put_ids(&mut self) -> Result<(), Error> {
        let ids = mem::take(&mut self.ids);
        let run = self.spill.write(ids.iter().map(|id| [*id]))?;
        self.declared.extend(run);
        Ok(())
    }
    pub fn push(&mut self, u: Use) -> Result<(), Error> {
        if self.held.len() == self.held.capacity() {
            // Never more than the limit, which doubling would be.
            let more = self.held.len().max(1024);
            let more = more.min(self.spill.most - self.held.len());
            self.held.reserve_exact(more);
        }
        self.held.push(u);
        if self.held.len() >= self.spill.most {
            self.put_uses()?;
        }
        Ok(())
    }
    fn put_uses(&mut self) -> Result<(), Error> {
        if self.held.is_empty() {
            return Ok(());
        }
        self.held.sort_unstable();
        let run = self
            .held
            .iter()
            .map(|(target, owner, edge)| [*target, *owner, *edge]);
        self.targets.push(self.spill.write(run)?);
        self.held.sort_unstable_by_key(|u| (u.2, u.1));
        let run = self.held.iter().map(|(_, owner, edge)| [*edge, *owner]);
        self.edges.push(self.spill.write(run)?);
        self.held.clear();
        Ok(())
    }
    /// Refuse a use whose target is not declared.
    pub fn check(&mut self) -> Result<(), Error> {
        if self.targets.is_empty() && self.declared.is_empty() {
            // Few enough to do without a file.
            self.held.sort_unstable();
            let is_right = covers(&self.ids, self.held.iter().map(|u| u.0));
            return is_right.then_some(()).ok_or(Error::Invalid);
        }
        self.put_ids()?;
        self.put_uses()?;
        self.held = vec![];
        let (spill, mut declared) = (&*self.spill, Entries::<1>::new(&self.declared));
        let mut uses = Merged::<3>::new(&self.targets, spill)?;
        let mut last = None;
        while let Some([target, ..]) = uses.next(spill)? {
            while last < Some(target) {
                let Some([id]) = declared.next(spill)? else {
                    return Err(Error::Invalid);
                };
                last = Some(id);
            }
            if last != Some(target) {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
    /// Build one of the indexes.
    pub fn build(&mut self, derived: Derived, sink: &mut impl Sink) -> Result<Pin, Error> {
        match derived {
            Derived::Incoming => self.incoming(sink),
            Derived::Owners => self.owners(sink),
        }
    }
    /// Build the index of who uses an occurrence, as [`super::assemble::incoming`].
    fn incoming(&mut self, sink: &mut impl Sink) -> Result<Pin, Error> {
        let mut out = MapBuilder::rising(Map::Reverse.shape());
        if self.targets.is_empty() {
            return assemble::incoming(&mut self.held, out, sink);
        }
        self.put_uses()?;
        self.held = vec![];
        let mut uses = Merged::<3>::new(&self.targets, self.spill)?;
        while let Some([target, owner, edge]) = uses.next(self.spill)? {
            out.push(sink, use_key(target, owner, edge), &[])?;
        }
        out.finish(sink)
    }
    /// Build the index of which occurrence has a use, as [`super::assemble::owners`].
    fn owners(&mut self, sink: &mut impl Sink) -> Result<Pin, Error> {
        let mut out = MapBuilder::rising(Map::Edges.shape());
        if self.edges.is_empty() {
            return assemble::owners(&mut self.held, out, sink);
        }
        self.put_uses()?;
        self.held = vec![];
        let mut uses = Merged::<2>::new(&self.edges, self.spill)?;
        while let Some([edge, owner]) = uses.next(self.spill)? {
            // As there, a repeated edge ID fails here.
            out.push(sink, edge_key(edge), &owner.to_le_bytes())?;
        }
        out.finish(sink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ordered2::{
            assemble::Assembler,
            load::{give, pieces},
            Body, Declared, EdgeDecl,
        },
        pin,
    };
    use std::{
        env, fs, process,
        sync::atomic::{AtomicU64, Ordering},
    };

    /// Keeps the digests in the order in which they come.
    #[derive(Default)]
    struct Names(Vec<Pin>);
    impl Sink for Names {
        fn put(&mut self, bytes: Vec<u8>) -> Pin {
            self.0.push(pin(&bytes));
            pin(&bytes)
        }
    }
    fn nameless() -> io::Result<File> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("knotrail-spill-{}-{n}", process::id()));
        let file = File::create_new(&path)?;
        fs::remove_file(path)?;
        Ok(file)
    }
    fn mixed(n: u64) -> u64 {
        n.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
    }
    const NODES: u64 = 40_000;
    /// Uses in an order that is none for either index, some targets used by many.
    fn row(id: u64) -> Result<Declared, Error> {
        let body = Body::new("N", id, &[]).unwrap();
        let uses = (0..id % 4).map(|slot| EdgeDecl {
            id: mixed(id * 4 + slot),
            target: 1 + mixed(id + slot * 7) % if slot == 0 { 3 } else { NODES },
            port: 0,
            weight: 1.0,
            body: body.clone(),
        });
        Ok((id, body.clone(), uses.collect()))
    }
    type Made = (Result<Pin, Error>, Vec<Pin>);
    fn made(graph: Assembler<'_, '_>, rows: impl Iterator<Item = Result<Declared, Error>>) -> Made {
        let mut names = Names::default();
        let roots = give(graph, &mut names, pin(b"source"), pieces(rows));
        (roots.map(|(roots, _)| pin(&roots.encode())), names.0)
    }
    /// With every limit the same objects come in the same order.
    #[test]
    fn a_graph_is_the_same_however_little_memory_sorts_it() {
        // The first rows, without the uses whose target is not among them.
        let given = |rows: u64| {
            (1..=rows).map(move |id| {
                row(id).map(|(id, body, mut uses)| {
                    uses.retain(|u| u.target <= rows);
                    (id, body, uses)
                })
            })
        };
        // The chunks are those of a graph that is built in memory, in an order of their own.
        let in_memory = |rows: u64| {
            let (root, mut pins) = made(Assembler::new(), given(rows));
            pins.sort_unstable();
            (root, pins)
        };
        let same = |rows: u64, limits: &[usize], with_file: fn(usize) -> bool| {
            let mut first: Option<Made> = None;
            for &most in limits {
                let mut spill = Spill::new(0, nameless);
                spill.most = most;
                let sorted = made(Assembler::within(&mut spill), given(rows));
                assert_eq!(spill.file.is_some(), with_file(most), "{most}");
                spill.finish().unwrap();
                assert!(sorted.0.is_ok());
                assert!(
                    first.get_or_insert_with(|| sorted.clone()) == &sorted,
                    "{most}"
                );
            }
            let (root, mut pins) = first.unwrap();
            pins.sort_unstable();
            assert!((root, pins) == in_memory(rows));
        };
        same(NODES, &[700, 9_999, 60_000, 60_001, 1 << 20], |_| true);
        // Few enough for memory: no file at all, unless the limit is low.
        same(20_000, &[700, 9_999, 1 << 20], |most| most < 1 << 20);
    }
    #[test]
    fn what_is_wrong_is_refused_with_little_memory_too() {
        let wrong = |change: fn(&mut EdgeDecl)| {
            let rows = (1..=NODES).map(move |id| {
                row(id).map(|(id, body, mut uses)| {
                    if id == NODES / 2 + 3 {
                        change(uses.last_mut().unwrap());
                    }
                    (id, body, uses)
                })
            });
            let mut spill = Spill::new(0, nameless);
            spill.most = 5_000;
            let sorted = made(Assembler::within(&mut spill), rows).0;
            spill.finish().unwrap();
            sorted
        };
        assert!(wrong(|_| {}).is_ok());
        for change in [
            |u: &mut EdgeDecl| u.target = NODES + 1,
            |u: &mut EdgeDecl| u.target = 0,
            // One of another run.
            |u: &mut EdgeDecl| u.id = mixed(4 * 7),
        ] {
            assert_eq!(wrong(change), Err(Error::Invalid));
        }
    }
    /// A disk that gives back something else, or nothing, ends it with the reason.
    #[test]
    fn a_file_that_changed_is_noticed() {
        for cut in [false, true] {
            let mut spill = Spill::new(0, nameless);
            spill.most = 5_000;
            let mut sorted = Sorted::new(&mut spill);
            for n in 0..10_000 {
                sorted.push((mixed(n), n, n)).unwrap();
            }
            let mut file = sorted.spill.file.as_ref().unwrap();
            if cut {
                file.set_len(100_000).unwrap();
            } else {
                file.seek(SeekFrom::Start(50_000)).unwrap();
                file.write_all(&[1, 2, 3]).unwrap();
            }
            let made = sorted.incoming(&mut Names::default());
            assert_eq!(made, Err(Error::Incomplete));
            let kind = match cut {
                true => io::ErrorKind::UnexpectedEof,
                false => io::ErrorKind::InvalidData,
            };
            assert_eq!(spill.finish().unwrap_err().kind(), kind);
        }
        let none = || Err(io::Error::from(io::ErrorKind::StorageFull));
        let mut spill = Spill::new(0, none);
        spill.most = 10;
        let sorted = made(Assembler::within(&mut spill), (1..=50).map(row));
        assert_eq!(sorted.0, Err(Error::Incomplete));
        assert_eq!(
            spill.finish().unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
    }
}
