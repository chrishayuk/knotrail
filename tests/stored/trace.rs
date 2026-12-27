//! Writes down how this thread changes the files of one directory, so that a test
//! can work out what a disk may hold after a loss of power.
//!
//! The index of a log (`-shm`) is left out. SQLite writes it through a mapping,
//! which no call shows, and rebuilds it when nobody has the database open.
use libc::{c_char, c_int, c_void, off_t, ssize_t};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{CStr, OsStr},
    fs, io, mem,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    rc::Rc,
};

const INDEX: &str = "-shm";

/// What the file system calls a file, whatever names it has. It gives the number of
/// a file that is gone to a new one, so the trace gives each new file its own.
pub type Inode = u64;
/// How far a sync asks for the bytes to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// On macOS `fsync` and `F_BARRIERFSYNC`. The device has them, maybe in its cache.
    Device,
    /// On macOS `F_FULLFSYNC`, on Linux any sync. The device was asked to empty its
    /// cache as well.
    Medium,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    File(Inode),
    /// The names in the directory.
    Names,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Create {
        name: String,
        inode: Inode,
    },
    Write {
        inode: Inode,
        at: usize,
        bytes: Vec<u8>,
    },
    Length {
        inode: Inode,
        len: usize,
    },
    Rename {
        from: String,
        to: String,
    },
    Link {
        name: String,
        inode: Inode,
    },
    Unlink {
        name: String,
    },
    Sync {
        what: Synced,
        reach: Reach,
    },
    /// Not a call. The caller was told that one more step is done.
    Done,
}
/// The files of a directory: which names there are and what is behind them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub names: BTreeMap<String, Inode>,
    pub bytes: BTreeMap<Inode, Rc<Vec<u8>>>,
}
impl Files {
    pub fn read(dir: &Path) -> Self {
        let mut out = Self::default();
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let name = entry.file_name().into_string().unwrap();
            if !name.ends_with(INDEX) {
                let inode = entry.metadata().unwrap().ino();
                out.names.insert(name, inode);
                out.bytes
                    .insert(inode, fs::read(entry.path()).unwrap().into());
            }
        }
        out
    }
    /// What each name leads to.
    pub fn content(&self) -> BTreeMap<&str, &[u8]> {
        let bytes = |inode| self.bytes.get(inode).map_or(&[][..], |bytes| bytes);
        let names = self.names.iter();
        names
            .map(|(name, inode)| (&name[..], bytes(inode)))
            .collect()
    }
}
/// All that happened in a directory, and what was there before.
#[derive(Clone, Debug)]
pub struct Trace {
    pub before: Files,
    pub ops: Vec<Op>,
}
struct Tape {
    dir: PathBuf,
    /// Of the directory.
    inode: Inode,
    /// What the trace calls each file.
    known: BTreeMap<Inode, Inode>,
    /// Goes down, while a file system begins with low numbers.
    next: Inode,
    ops: Vec<Op>,
}
thread_local! {
    static TAPE: RefCell<Option<Tape>> = const { RefCell::new(None) };
}
/// Write down what this thread does to the files of a directory.
pub fn record<T>(dir: &Path, run: impl FnOnce() -> T) -> (T, Trace) {
    let before = Files::read(dir);
    let tape = Tape {
        dir: dir.into(),
        inode: fs::metadata(dir).unwrap().ino(),
        known: before.names.values().map(|n| (*n, *n)).collect(),
        next: Inode::MAX,
        ops: vec![],
    };
    TAPE.set(Some(tape));
    let out = run();
    let ops = TAPE.take().unwrap().ops;
    (out, Trace { before, ops })
}
/// The caller was told that a step is done.
pub fn done() {
    note(|_| Some(Op::Done));
}
/// The note itself may use the system, so nothing is written down meanwhile. A
/// thread that is ending has no tape any more.
fn note(op: impl FnOnce(&mut Tape) -> Option<Op>) {
    let tape = TAPE.try_with(RefCell::take);
    let Ok(Some(mut tape)) = tape else { return };
    let op = op(&mut tape);
    tape.ops.extend(op);
    TAPE.set(Some(tape));
}
impl Tape {
    /// The name of a file in the directory, or None if it is elsewhere.
    fn name(&self, path: *const c_char) -> Option<String> {
        let path = path_of(path);
        let is_index = path.as_os_str().as_bytes().ends_with(INDEX.as_bytes());
        let parent = fs::metadata(path.parent()?).ok()?;
        if is_index || parent.ino() != self.inode {
            return None;
        }
        Some(path.file_name()?.to_str().unwrap().into())
    }
    fn inode_of(&self, name: &str) -> Inode {
        let inode = fs::symlink_metadata(self.dir.join(name)).unwrap().ino();
        self.known[&inode]
    }
    fn create(&mut self, name: &str) -> Inode {
        let inode = fs::symlink_metadata(self.dir.join(name)).unwrap().ino();
        self.next -= 1;
        self.known.insert(inode, self.next);
        self.next
    }
    fn file(&self, fd: c_int) -> Option<Inode> {
        // SAFETY: a zeroed one is valid, and the system only fills it in.
        let inode = unsafe {
            let mut found: libc::stat = mem::zeroed();
            assert_eq!(libc::fstat(fd, &mut found), 0);
            found.st_ino
        };
        self.known.get(&inode).copied()
    }
}
fn path_of<'a>(path: *const c_char) -> &'a Path {
    // SAFETY: whoever made the call gave it a string that ends in zero.
    let path = unsafe { CStr::from_ptr(path) };
    Path::new(OsStr::from_bytes(path.to_bytes()))
}
/// Whether the path leads to something, asked before it is opened.
pub fn is_there(path: *const c_char) -> bool {
    let is_on = TAPE.try_with(|tape| tape.borrow().is_some());
    is_on.unwrap_or(false) && path_of(path).exists()
}
pub fn opened(path: *const c_char, flags: c_int, was_there: bool) {
    note(|tape| {
        let Some(name) = tape.name(path) else {
            // It can have the number of a file that is gone.
            if let Some(new) = fs::metadata(path_of(path)).ok().filter(|_| !was_there) {
                tape.known.remove(&new.ino());
            }
            return None;
        };
        if !was_there {
            let inode = tape.create(&name);
            return Some(Op::Create { name, inode });
        }
        let inode = tape.inode_of(&name);
        (flags & libc::O_TRUNC != 0).then_some(Op::Length { inode, len: 0 })
    });
}
/// `at` is None for a write at the position of the file.
pub fn wrote(fd: c_int, bytes: *const c_void, len: ssize_t, at: Option<off_t>) {
    if len <= 0 {
        return;
    }
    note(|tape| {
        let inode = tape.file(fd)?;
        // SAFETY: the file is open, and the caller gave that many bytes.
        let (now, bytes) = unsafe {
            let now = libc::lseek(fd, 0, libc::SEEK_CUR);
            (now, std::slice::from_raw_parts(bytes.cast(), len as usize))
        };
        let at = at.unwrap_or(now - len as off_t) as usize;
        let bytes = bytes.to_vec();
        Some(Op::Write { inode, at, bytes })
    });
}
pub fn cut(fd: c_int, len: off_t) {
    note(|tape| {
        let (inode, len) = (tape.file(fd)?, len as usize);
        Some(Op::Length { inode, len })
    });
}
pub fn synced(fd: c_int, reach: Reach) {
    note(|tape| {
        // SAFETY: as in `file`.
        let inode = unsafe {
            let mut found: libc::stat = mem::zeroed();
            assert_eq!(libc::fstat(fd, &mut found), 0);
            found.st_ino
        };
        let what = match inode == tape.inode {
            true => Synced::Names,
            false => Synced::File(tape.file(fd)?),
        };
        Some(Op::Sync { what, reach })
    });
}
pub fn unlinked(path: *const c_char) {
    note(|tape| {
        Some(Op::Unlink {
            name: tape.name(path)?,
        })
    });
}
pub fn renamed(from: *const c_char, to: *const c_char) {
    note(|tape| match (tape.name(from), tape.name(to)) {
        (None, None) => None,
        (from, to) => {
            let what = "a file never moves to another directory";
            let (from, to) = (from.expect(what), to.expect(what));
            Some(Op::Rename { from, to })
        }
    });
}
pub fn linked(to: *const c_char) {
    note(|tape| {
        let name = tape.name(to)?;
        let inode = tape.inode_of(&name);
        Some(Op::Link { name, inode })
    });
}
/// The engine makes the file first, so that the system cannot clone it.
pub fn cloned(to: *const c_char) {
    note(|tape| match tape.name(to) {
        Some(name) => panic!("the model knows no clones: {name}"),
        None => None,
    });
}
/// The system copies the bytes by itself. Taken as one write.
pub fn copied(from: c_int, to: c_int) {
    note(|tape| {
        let inode = tape.file(to)?;
        let bytes = whole(from).unwrap();
        Some(Op::Write {
            inode,
            at: 0,
            bytes,
        })
    });
}
/// The same, a part at a time, from where both files are.
pub fn copied_on(from: c_int, to: c_int, len: ssize_t) {
    if len <= 0 {
        return;
    }
    note(|tape| {
        let inode = tape.file(to)?;
        // SAFETY: both files are open.
        let now = [from, to].map(|fd| unsafe { libc::lseek(fd, 0, libc::SEEK_CUR) } - len as off_t);
        let [start, at] = now.map(|at| at as usize);
        let bytes = whole(from).unwrap()[start..start + len as usize].to_vec();
        Some(Op::Write { inode, at, bytes })
    });
}
fn whole(fd: c_int) -> io::Result<Vec<u8>> {
    let (mut out, mut buffer) = (vec![], vec![0; 1 << 16]);
    loop {
        // SAFETY: the buffer is as long as said.
        let len = unsafe {
            let into = buffer.as_mut_ptr().cast();
            libc::pread(fd, into, buffer.len(), out.len() as off_t)
        };
        match len {
            0 => return Ok(out),
            1.. => out.extend(&buffer[..len as usize]),
            _ => return Err(io::Error::last_os_error()),
        }
    }
}
