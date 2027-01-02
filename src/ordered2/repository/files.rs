//! The files beside a database: their names, how they get them, and which of
//! them are ours.
use super::{sql, Pack};
use crate::{
    database::{connect, sibling, JOURNAL},
    ordered2::{
        place::{at, directory, target, with_suffix},
        segment, Failure, Store, Verify,
    },
    Error, Pin,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    fs::{self, File},
    io::{
        self, BufWriter,
        ErrorKind::{NotFound, PermissionDenied},
        Read, Seek,
    },
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

const PACK: &str = "pack";
/// Packs still being written.
const PARTIAL: &str = "partial";
const PARTIAL_JOURNAL: &str = "partial-journal";
const TAKEN: &str = "there is something already";

/// How many bytes of the copy stand in the name of a file.
const NAMED: usize = 8;
const WRITE_BUFFER: usize = 1 << 20;

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
/// Every sync empties the cache of the device until [`Repository::ready`] says
/// otherwise. So a new file is whole whatever its durability, and a checkpoint is
/// always: it writes over the only copy of what was published long ago. Whichever
/// connection is closed last makes one.
///
/// [`Repository::ready`]: super::Repository::ready
pub(super) fn connect_safely(file: &Path, more: OpenFlags) -> rusqlite::Result<Connection> {
    let db = connect(file, more)?;
    for flush in [sql::FLUSH_CHECKPOINT, sql::FLUSH_DEVICE] {
        db.pragma_update(None, flush, true)?;
    }
    Ok(db)
}
/// A database and the names of what lies beside it. They carry a part of the
/// random number of this copy, so nobody takes the files of another one for
/// its own.
#[derive(Clone, Debug)]
pub(super) struct Files {
    /// With all links followed.
    pub file: PathBuf,
    pub copy: Pin,
}
impl Files {
    fn beside(&self, rest: &str) -> PathBuf {
        let copy = hex(&self.copy[..NAMED]);
        sibling(&self.file, &format!(".{copy}.{rest}"))
    }
    pub fn pack(&self, pin: &Pin) -> PathBuf {
        self.beside(&format!("{}.{PACK}", hex(pin)))
    }
    /// Write a complete pack under its final name before any row names it.
    ///
    /// Only if no file had that name before is it added to `made`, also if this fails
    /// after that. Nothing else tells whose it is: one that was there can be the only
    /// copy of what it holds, although no row names it any more.
    pub fn install(
        &self,
        made: &mut Vec<Pack>,
        fill: impl FnOnce(&mut BufWriter<File>) -> Result<Pin, Failure>,
    ) -> Result<Pack, Failure> {
        let mut is_new = false;
        let pack = self.write_new(replace, |partial, file| {
            let mut out = BufWriter::with_capacity(WRITE_BUFFER, file);
            let pin = fill(&mut out)?;
            out.into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()?;
            let pack = Pack::measure(partial, pin, self.pack(&pin))?;
            is_new = !pack.path.try_exists()?;
            Ok((pack.path.clone(), pack))
        })?;
        made.extend(is_new.then(|| pack.clone()));
        File::open(directory(&self.file))?.sync_all()?;
        Ok(pack)
    }
    /// Give a file its name when it is complete. `write` gets a new file that
    /// nobody else uses and says which name it is to have.
    pub fn write_new<T>(
        &self,
        give: fn(&Path, &Path) -> io::Result<()>,
        write: impl FnOnce(&Path, File) -> Result<(PathBuf, T), Failure>,
    ) -> Result<T, Failure> {
        let (partial, file) = self.unfinished()?;
        let done = write(&partial, file).and_then(|(name, out)| {
            give(&partial, &name)?;
            Ok(out)
        });
        done.inspect_err(|_| {
            // Best effort. A leftover is harmless and is listed as unreferenced.
            let _ = fs::remove_file(&partial);
            let _ = fs::remove_file(sibling(&partial, JOURNAL));
        })
    }
    /// Find out whether [`take`] can work, before much is written for nothing.
    pub fn has_links(&self, partial: &Path) -> io::Result<()> {
        let (second, _) = self.unfinished()?;
        fs::remove_file(&second)?;
        let linked = fs::hard_link(partial, &second);
        let _ = fs::remove_file(&second);
        match linked {
            Err(e) if e.kind() == io::ErrorKind::StorageFull => Err(e),
            // Both names were made here, so it is the file system that has none.
            Err(e) => Err(at(io::ErrorKind::Unsupported, no_link(&e), &self.file)),
            Ok(()) => Ok(()),
        }
    }
    /// A file for this process alone, on the same disk. It has no name any more, so the
    /// system removes it when it is closed or the process ends.
    #[cfg(feature = "dense")]
    pub fn nameless(&self) -> io::Result<File> {
        let (name, file) = self.unfinished()?;
        fs::remove_file(name)?;
        Ok(file)
    }
    /// Processes on several machines can have the same number and share a volume,
    /// so a name that is taken is left alone.
    fn unfinished(&self) -> io::Result<(PathBuf, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let partial = self.beside(&format!("{}-{next}.{PARTIAL}", process::id()));
            // SQLite would take an old journal for that of the new file.
            if sibling(&partial, JOURNAL).try_exists()? {
                continue;
            }
            match File::create_new(&partial) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                made => return Ok((partial, made?)),
            }
        }
    }
    /// Remove them all, as well as that goes. Only for a new copy that did not become
    /// one, since nobody else has files with its number.
    pub fn remove_all(&self) {
        for left in self.all().unwrap_or_default() {
            let _ = fs::remove_file(left);
        }
    }
    /// Every pack of this copy, and every file that it began to write.
    pub fn all(&self) -> io::Result<Vec<PathBuf>> {
        let mut prefix = self.file.file_name().unwrap_or_default().to_os_string();
        prefix.push(format!(".{}.", hex(&self.copy[..NAMED])));
        let mut out = vec![];
        for entry in fs::read_dir(directory(&self.file))? {
            let name = entry?.file_name();
            let rest = name.as_encoded_bytes();
            let rest = rest.strip_prefix(prefix.as_encoded_bytes());
            let rest = rest.and_then(|rest| str::from_utf8(rest).ok());
            let parts = rest.and_then(|rest| rest.rsplit_once('.'));
            let is_ours = |(stem, extension)| match extension {
                PACK => is_hex(stem, size_of::<Pin>()),
                PARTIAL | PARTIAL_JOURNAL => is_unfinished(stem),
                _ => false,
            };
            if parts.is_some_and(is_ours) {
                out.push(self.file.with_file_name(name));
            }
        }
        out.sort();
        Ok(out)
    }
}
impl Pack {
    /// What a file holds that will have this name.
    fn measure(written: &Path, pin: Pin, path: PathBuf) -> Result<Self, Failure> {
        let mut file = File::open(written)?;
        let length = file.metadata()?.len();
        let size = usize::try_from(length).map_err(|_| Error::Limit)?;
        #[cfg(feature = "dense")]
        let form = super::dense::form(&mut file)?;
        #[cfg(feature = "dense")]
        if form != super::dense::Form::Usual {
            let objects = match form {
                super::dense::Form::Dense => super::dense::count(&mut file, size)?,
                _ => super::changes::count(&mut file, size)?,
            } as u64;
            return Ok(Self {
                pin,
                path,
                length,
                objects,
            });
        }
        let mut head = [0; segment::HEADER];
        file.rewind()?;
        file.read_exact(&mut head)?;
        let (objects, _) = segment::measure(&head, size)?;
        Ok(Self {
            pin,
            path,
            length,
            objects: objects as u64,
        })
    }
    #[cfg(feature = "dense")]
    pub(super) fn form(&self) -> Result<super::dense::Form, Failure> {
        let form = File::open(&self.path).and_then(|mut file| super::dense::form(&mut file));
        Ok(form.map_err(|e| unread(&e, &self.path))?)
    }
    /// Give a store what these bytes of the file hold.
    pub(super) fn attach_to(
        &self,
        store: &mut Store<'_>,
        bytes: Vec<u8>,
        verify: Verify,
    ) -> Result<(), Failure> {
        #[cfg(feature = "dense")]
        if bytes.starts_with(crate::ordered2::dense::MAGIC) {
            return Ok(store.admit(super::dense::expand(&bytes, self)?)?);
        }
        self.agrees(&bytes)?;
        Ok(store.attach(bytes, self.pin, verify)?)
    }
    /// Whether these bytes are as long as the row says and count as many objects.
    pub(super) fn agrees(&self, bytes: &[u8]) -> Result<(), Failure> {
        let (objects, _) = segment::measure_named(bytes, bytes.len(), self.pin)?;
        match (bytes.len() as u64, objects as u64) == (self.length, self.objects) {
            true => Ok(()),
            false => {
                let what = "a pack is not as long or as full as the database says";
                Err(at(io::ErrorKind::InvalidData, what, &self.path).into())
            }
        }
    }
    /// Notice a pack that is not there or was cut. This reads none of it.
    pub(super) fn check(&self) -> Result<(), Failure> {
        let found = fs::metadata(&self.path).map_err(|e| unread(&e, &self.path))?;
        if found.len() != self.length {
            let what = format!("a pack has {} bytes and not {}", found.len(), self.length);
            return Err(at(io::ErrorKind::InvalidData, what, &self.path).into());
        }
        Ok(())
    }
}
/// For a pack, whose name says what is in it.
pub(super) fn replace(partial: &Path, name: &Path) -> io::Result<()> {
    fs::rename(partial, name)
}
pub(super) fn unread(e: &io::Error, pack: &Path) -> io::Error {
    at(e.kind(), format!("a pack cannot be read ({e})"), pack)
}
fn no_link(e: &io::Error) -> String {
    format!("a backup takes its name with a hard link, which failed ({e})")
}
/// Give a file its name only if nobody has it. A rename would replace what
/// somebody else put there meanwhile. A second name for the file cannot, and it
/// is there with all its content or not at all.
pub(super) fn take(partial: &Path, name: &Path) -> io::Result<()> {
    use io::ErrorKind::AlreadyExists;
    fs::hard_link(partial, name).map_err(|e| match e.kind() {
        AlreadyExists => at(AlreadyExists, TAKEN, name),
        kind => at(kind, no_link(&e), name),
    })?;
    // Best effort, since the backup is there. The other name is unreferenced.
    let _ = fs::remove_file(partial);
    Ok(())
}
fn is_hex(text: &str, bytes: usize) -> bool {
    let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    text.len() == 2 * bytes && text.bytes().all(is_digit)
}
fn is_unfinished(stem: &str) -> bool {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let numbers = stem.split_once('-');
    numbers.is_some_and(|(process, next)| is_number(process) && is_number(next))
}
/// Whether the packs of a lost database may lie there. The file system decides
/// which spellings are one name. Where it tells nobody what is in a directory,
/// nobody is warned.
fn has_packs(file: &Path) -> io::Result<bool> {
    let entries = match fs::read_dir(directory(file)) {
        Err(e) if [NotFound, PermissionDenied].contains(&e.kind()) => return Ok(false),
        entries => entries?,
    };
    for entry in entries {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        let Some((rest, PACK)) = name.rsplit_once('.') else {
            continue;
        };
        let mut parts = rest.rsplit('.');
        let Some(pin) = parts.next().filter(|part| is_hex(part, size_of::<Pin>())) else {
            continue;
        };
        // Versions before 0.9 named no copy.
        let copy = parts.next().filter(|part| is_hex(part, NAMED));
        let copied = copy.map(|copy| format!(".{copy}.{pin}.{PACK}"));
        for name in copied.into_iter().chain([format!(".{pin}.{PACK}")]) {
            if with_suffix(file, &name).try_exists()? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
/// The same for what a link leads to.
pub(super) fn is_lost(file: &Path) -> io::Result<bool> {
    has_packs(&target(file))
}
pub(super) fn exists(file: &Path) -> Failure {
    let kind = io::ErrorKind::AlreadyExists;
    at(kind, TAKEN, file).into()
}
/// Refuse a path where nothing is.
pub(super) fn found(file: &Path) -> Result<(), Failure> {
    if file.try_exists()? {
        return Ok(());
    }
    if is_lost(file)? {
        return Err(lost(file));
    }
    Err(at(io::ErrorKind::NotFound, "no such file", file).into())
}
pub(super) fn lost(file: &Path) -> Failure {
    let what = "the database is lost and its packs are there";
    at(io::ErrorKind::NotFound, what, file).into()
}
