//! The pages that a transaction writes, read from SQLite's write-ahead log.
//!
//! The format of that log is fixed and documented: <https://sqlite.org/fileformat2.html#walformat>.
//! The database itself is never opened here, since closing it would take the locks of
//! SQLite away. Its log has no locks.
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

const HEAD: usize = 32;
const FRAME: usize = 24;
const MAGIC: u32 = 0x377f_0682;
const VERSION: u32 = 3_007_000;

fn number(bytes: &[u8]) -> u32 {
    bytes[..4]
        .iter()
        .fold(0, |n, byte| n << 8 | u32::from(*byte))
}
/// The sum that every frame continues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sum(u32, u32);
impl Sum {
    fn read(bytes: &[u8]) -> Self {
        Self(number(bytes), number(&bytes[4..]))
    }
    fn add(&mut self, bytes: &[u8], is_big: bool) {
        let word = |bytes: &[u8]| match is_big {
            true => number(bytes),
            false => number(bytes).swap_bytes(),
        };
        for two in bytes.as_chunks::<8>().0 {
            self.0 = self.0.wrapping_add(word(two)).wrapping_add(self.1);
            self.1 = self.1.wrapping_add(word(&two[4..])).wrapping_add(self.0);
        }
    }
}
/// How far the log was read, and what it says there. Everything before belongs to
/// transactions that were committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    /// Others after the log began anew.
    salts: [u8; 8],
    frames: u64,
    sum: Sum,
}
/// The log as it lies there now.
pub(super) struct Frames<'f> {
    file: &'f File,
    page: usize,
    is_big: bool,
    begin: Mark,
}
/// None if there is no such frame yet.
fn fill(file: &mut &File, into: &mut [u8]) -> io::Result<bool> {
    match file.read_exact(into) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        done => done.map(|()| true),
    }
}
impl<'f> Frames<'f> {
    /// None if nothing was written since the log was emptied, or if it is not one that
    /// this knows.
    pub fn of(mut file: &'f File, page: usize) -> io::Result<Option<Self>> {
        let mut head = [0; HEAD];
        file.seek(SeekFrom::Start(0))?;
        if !fill(&mut file, &mut head)? {
            return Ok(None);
        }
        let is_big = number(&head) & 1 == 1;
        let is_known = number(&head) & !1 == MAGIC
            && number(&head[4..]) == VERSION
            && number(&head[8..]) as usize == page;
        let mut sum = Sum(0, 0);
        sum.add(&head[..24], is_big);
        if !is_known || sum != Sum::read(&head[24..]) {
            return Ok(None);
        }
        let mut salts = [0; 8];
        salts.copy_from_slice(&head[16..24]);
        let begin = Mark {
            salts,
            frames: 0,
            sum,
        };
        Ok(Some(Self {
            file,
            page,
            is_big,
            begin,
        }))
    }
    /// Where the next transaction begins, if everything that was committed before was seen.
    /// SQLite begins the log anew only when all of it is in the database.
    pub fn after(&self, mark: &Mark) -> Mark {
        match self.begin.salts == mark.salts {
            true => *mark,
            false => self.begin,
        }
    }
    pub fn begin(&self) -> Mark {
        self.begin
    }
    fn go_to(&self, frame: u64) -> io::Result<()> {
        let mut file = self.file;
        let at = HEAD as u64 + frame * (FRAME + self.page) as u64;
        file.seek(SeekFrom::Start(at)).map(drop)
    }
    /// The numbers of all pages that stand behind a mark, committed or not. Behind those
    /// of the transaction that writes there can be others of one that was given up, so
    /// these can be too many and never too few.
    pub fn numbers(&self, from: &Mark) -> io::Result<Vec<u32>> {
        let mut file = self.file;
        let (mut head, mut all) = ([0; FRAME], vec![]);
        for frame in from.frames.. {
            self.go_to(frame)?;
            if !fill(&mut file, &mut head)? || head[8..16] != self.begin.salts {
                break;
            }
            all.push(number(&head));
        }
        Ok(all)
    }
    /// Look at the pages of the transactions that were committed behind a mark, only of the
    /// first one or of all. Returns the mark behind them. What a stopped process left is no
    /// transaction, since its sums do not go on. So pages can be looked at that belong to
    /// none, and if the mark is the same, all of them did.
    pub fn committed(
        &self,
        from: &Mark,
        is_one: bool,
        mut look: impl FnMut(u32, &[u8]),
    ) -> io::Result<Mark> {
        let mut file = self.file;
        let (mut end, mut now) = (*from, *from);
        let (mut head, mut bytes) = ([0; FRAME], vec![0; self.page]);
        self.go_to(from.frames)?;
        while fill(&mut file, &mut head)? && fill(&mut file, &mut bytes)? {
            now.sum.add(&head[..8], self.is_big);
            now.sum.add(&bytes, self.is_big);
            now.frames += 1;
            if head[8..16] != self.begin.salts || now.sum != Sum::read(&head[16..]) {
                break;
            }
            look(number(&head), &bytes);
            if number(&head[4..]) != 0 {
                end = now;
                if is_one {
                    break;
                }
            }
        }
        Ok(end)
    }
}
