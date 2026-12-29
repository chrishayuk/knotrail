//! The pages that a transaction writes, read from SQLite's write-ahead log.
//!
//! The format of that log is fixed and documented: <https://sqlite.org/fileformat2.html#walformat>.
//! The database itself is never opened here, since closing it would take the locks of
//! SQLite away. Its log has no locks.
use crate::{pin, Pin};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

const HEAD: usize = 32;
const FRAME: usize = 24;
const MAGIC: u32 = 0x377f_0682;
const VERSION: u32 = 3_007_000;
/// Stands for the salts in a frame that gets its sum at the commit.
const UNSUMMED: [u8; 8] = [0; 8];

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
    /// The numbers of all pages that stand behind a mark, committed or not. **These can be
    /// too many and never too few,** if nobody else has committed since and the mark is the
    /// end of what was.
    ///
    /// A transaction writes its frames one behind the other from there on. Each has the salts
    /// of the log, or zeros: as soon as SQLite writes a page of it a second time, in its old
    /// place, all later frames get zeros until the commit, which puts the salts in. So the
    /// first frame with any other salts is one from before the log began anew, when the
    /// first salt was smaller. **If it is not, this is not understood, and an error.** Those
    /// with zeros can also be left from a transaction that was given up. Nothing in the file
    /// tells them from new ones, so they count.
    ///
    /// Each comes with its frame. **The first one of a number is what counts,** since a
    /// transaction writes a page again in its old place. A later one is left from before.
    pub fn numbers(&self, from: &Mark) -> io::Result<BTreeMap<u32, u64>> {
        let mut all = BTreeMap::new();
        for (page, frame) in self.behind(from)? {
            all.entry(page).or_insert(frame);
        }
        Ok(all)
    }
    fn behind(&self, from: &Mark) -> io::Result<Vec<(u32, u64)>> {
        let mut file = self.file;
        let (mut head, mut all) = ([0; FRAME], vec![]);
        for frame in from.frames.. {
            self.go_to(frame)?;
            if !fill(&mut file, &mut head)? {
                break;
            }
            if head[8..16] != self.begin.salts && head[8..16] != UNSUMMED {
                // It wraps around.
                let ago = number(&self.begin.salts).wrapping_sub(number(&head[8..]));
                match ago {
                    1..=0x7fff_ffff => break,
                    _ => return Err(io::ErrorKind::InvalidData.into()),
                }
            }
            all.push((number(&head), frame));
        }
        Ok(all)
    }
    /// Every frame that lies behind a mark at the beginning of a transaction, with a digest of
    /// its page. It was left from one that was taken back.
    pub fn left(&self, from: &Mark) -> io::Result<BTreeMap<u64, Pin>> {
        let frames = self.behind(from)?.into_iter();
        // The salts and sums in front are only written at the commit.
        frames
            .map(|(_, frame)| Ok((frame, pin(&self.content(frame)?))))
            .collect()
    }
    /// What a frame says of its page.
    pub fn content(&self, frame: u64) -> io::Result<Vec<u8>> {
        let mut file = self.file;
        let mut bytes = vec![0; FRAME + self.page];
        self.go_to(frame)?;
        file.read_exact(&mut bytes)?;
        Ok(bytes.split_off(FRAME))
    }
    /// Look at the pages of the transactions that were committed behind a mark, only of the
    /// first one or of all. Returns the mark behind them. What a stopped process left is no
    /// transaction, since its sums do not go on. **So pages can be looked at that belong to
    /// none.** Only with the last page of a transaction it is said that it is one.
    pub fn committed(
        &self,
        from: &Mark,
        is_one: bool,
        mut look: impl FnMut(u32, &[u8], bool),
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
            let is_last = number(&head[4..]) != 0;
            look(number(&head), &bytes, is_last);
            if is_last {
                end = now;
                if is_one {
                    break;
                }
            }
        }
        Ok(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{params, Connection, TransactionBehavior};
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process,
    };

    const PAGE: usize = 4096;
    /// Pages that SQLite keeps in memory. The second is 2 MB, as by default.
    const CACHES: [(i64, u64); 2] = [(6, 40), (-2000, 900)];

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }
    struct Dice(u64);
    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005);
            self.0 = self.0.wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % n
        }
    }
    /// The database as a reader sees it, without a change of the files themselves.
    fn content(dir: &Path) -> Vec<u8> {
        let to = dir.join("copy");
        fs::copy(dir.join("db"), &to).unwrap();
        fs::copy(dir.join("db-wal"), dir.join("copy-wal")).unwrap();
        let db = Connection::open(&to).unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        drop(db);
        let bytes = fs::read(&to).unwrap();
        for name in ["copy", "copy-wal", "copy-shm"] {
            _ = fs::remove_file(dir.join(name));
        }
        bytes
    }
    fn change(db: &Connection, dice: &mut Dice, steps: u64) {
        for _ in 0..steps {
            let id = dice.below(400) as i64;
            let size = [30, 600, 5000, 20_000][dice.below(4) as usize];
            match dice.below(5) {
                0 => db.execute("DELETE FROM a WHERE id=?1", [id]),
                1 => db.execute(
                    "UPDATE b SET x=randomblob(?2) WHERE k=?1",
                    params![id, size],
                ),
                2 => db.execute(
                    "INSERT OR REPLACE INTO b VALUES(?1,randomblob(?2))",
                    params![id, size],
                ),
                _ => db.execute(
                    "INSERT OR REPLACE INTO a VALUES(?1,randomblob(?2))",
                    params![id, size],
                ),
            }
            .unwrap();
        }
    }
    /// SQLite takes none of it either: the sums go on from each frame to the next.
    #[test]
    fn a_transaction_that_is_not_whole_in_the_log_is_none() {
        let dir = Dir(env::temp_dir().join(format!("knotrail-sums-{}", process::id())));
        fs::create_dir(&dir.0).unwrap();
        let db = Connection::open(dir.0.join("db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE a(x)")
            .unwrap();
        let (path, copy) = (dir.0.join("db-wal"), dir.0.join("copy"));
        let first = fs::metadata(&path).unwrap().len() as usize;
        db.execute("INSERT INTO a VALUES(1)", []).unwrap();
        let whole = fs::read(&path).unwrap();
        assert!(whole.len() > first);
        let marks = |bytes: &[u8]| {
            fs::write(&copy, bytes).unwrap();
            let log = File::open(&copy).unwrap();
            let log = Frames::of(&log, PAGE).unwrap().unwrap();
            let end = log.committed(&log.begin(), false, |_, _, _| {}).unwrap();
            end.frames as usize * (FRAME + PAGE) + HEAD
        };
        assert_eq!(marks(&whole), whole.len());
        for at in [0, 5, 16, 23, FRAME, FRAME + PAGE - 1] {
            let mut broken = whole.clone();
            broken[first + at] ^= 1;
            assert_eq!(marks(&broken), first, "{at}");
        }
    }
    /// Whatever a transaction does, its pages are known before it is committed.
    #[test]
    fn every_page_that_a_transaction_changes_is_listed_before_its_commit() {
        let mut again = 0;
        for (seed, (cache, steps)) in (0..).zip(CACHES.repeat(3)) {
            let dir =
                Dir(env::temp_dir().join(format!("knotrail-frames-{}-{seed}", process::id())));
            fs::create_dir(&dir.0).unwrap();
            let path = dir.0.join("db");
            let mut db = Connection::open(&path).unwrap();
            db.execute_batch(
                "PRAGMA journal_mode=WAL; CREATE TABLE a(id INTEGER PRIMARY KEY, x);
                 CREATE TABLE b(k INTEGER PRIMARY KEY, x) WITHOUT ROWID;",
            )
            .unwrap();
            db.pragma_update(None, "cache_size", cache).unwrap();
            let other = Connection::open(&path).unwrap();
            let log = File::open(dir.0.join("db-wal")).unwrap();
            let frames = || Frames::of(&log, PAGE).unwrap();
            let end = |from: &Mark| match frames() {
                Some(log) => log
                    .committed(&log.after(from), false, |_, _, _| {})
                    .unwrap(),
                None => *from,
            };
            let mut mark = end(&frames().unwrap().begin());
            let mut dice = Dice(seed + 1);
            for _ in 0..12 {
                let how = ["PASSIVE", "RESTART", "TRUNCATE"][dice.below(3) as usize];
                if dice.below(3) == 0 {
                    let sql = format!("PRAGMA wal_checkpoint({how})");
                    other.query_row(&sql, [], |_| Ok(())).unwrap();
                }
                let before = content(&dir.0);
                let tx = db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .unwrap();
                change(&tx, &mut dice, 1 + dice_steps(steps, seed));
                if dice.below(2) == 0 {
                    // What it wrote to the log since stays there and does not count.
                    tx.execute_batch("SAVEPOINT s").unwrap();
                    change(&tx, &mut dice, steps / 2);
                    tx.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
                    change(&tx, &mut dice, steps / 4);
                }
                if dice.below(4) == 0 {
                    tx.rollback().unwrap();
                    continue;
                }
                tx.cache_flush().unwrap();
                let now = frames().unwrap();
                let listed = now.numbers(&now.after(&mark)).unwrap();
                tx.commit().unwrap();
                mark = end(&mark);
                let after = content(&dir.0);
                let old = before.chunks(PAGE).map(Some).chain(std::iter::repeat(None));
                for (page, (new, old)) in (1..).zip(after.chunks(PAGE).zip(old)) {
                    let is_known = page == 1 || old == Some(new) || listed.contains_key(&page);
                    assert!(is_known, "page {page} with a cache of {cache}, seed {seed}");
                }
                again += u32::from(listed.len() > 1);
            }
        }
        assert!(again > 20);
    }
    fn dice_steps(steps: u64, seed: u64) -> u64 {
        steps * (seed % 3 + 1) / 2
    }
}
