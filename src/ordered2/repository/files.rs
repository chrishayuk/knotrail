//! The files beside a database: their names, how they get them, and which of
//! them are ours.
use crate::{
    database::{sibling, JOURNAL},
    ordered2::{
        place::{at, directory, target, with_suffix},
        Failure,
    },
    Pin,
};
use std::{
    fs::{self, File},
    io::{
        self,
        ErrorKind::{NotFound, PermissionDenied},
    },
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) const PACK: &str = "pack";
/// Packs still being written.
pub(super) const PARTIAL: &str = "partial";
pub(super) const PARTIAL_JOURNAL: &str = "partial-journal";
const TAKEN: &str = "there is something already";

pub(super) fn pack_of(file: &Path, pin: Pin) -> PathBuf {
    let stem: String = pin.iter().map(|b| format!("{b:02x}")).collect();
    sibling(file, &format!(".{stem}.{PACK}"))
}
/// Give a file its name when it is complete. `write` gets a new file that
/// nobody else uses and says which name it is to have.
pub(super) fn write_new<T>(
    beside: &Path,
    give: fn(&Path, &Path) -> io::Result<()>,
    write: impl FnOnce(&Path, File) -> Result<(PathBuf, T), Failure>,
) -> Result<T, Failure> {
    let (partial, file) = unfinished(beside)?;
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
/// For a pack, whose name says what is in it.
pub(super) fn replace(partial: &Path, name: &Path) -> io::Result<()> {
    fs::rename(partial, name)
}
pub(super) fn unread(e: &io::Error, pack: &Path) -> io::Error {
    at(e.kind(), format!("a pack cannot be read ({e})"), pack)
}
pub(super) fn no_link(e: &io::Error) -> String {
    format!("a backup takes its name with a hard link, which failed ({e})")
}
/// Find out whether [`take`] can work, before much is written for nothing.
pub(super) fn has_links(partial: &Path, name: &Path) -> io::Result<()> {
    let (second, _) = unfinished(name)?;
    fs::remove_file(&second)?;
    let linked = fs::hard_link(partial, &second);
    let _ = fs::remove_file(&second);
    match linked {
        Err(e) if e.kind() == io::ErrorKind::StorageFull => Err(e),
        // Both names were made here, so it is the file system that has none.
        Err(e) => Err(at(io::ErrorKind::Unsupported, no_link(&e), name)),
        Ok(()) => Ok(()),
    }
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
/// Processes on several machines can have the same number and share a volume,
/// so a name that is taken is left alone.
pub(super) fn unfinished(file: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let partial = sibling(file, &format!(".{}-{next}.{PARTIAL}", process::id()));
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
pub(super) fn is_pin(stem: &str) -> bool {
    let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    stem.len() == 2 * size_of::<Pin>() && stem.bytes().all(is_digit)
}
/// Versions before 0.8 used only the number of the process.
pub(super) fn is_unfinished(stem: &str) -> bool {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (process, next) = stem.split_once('-').unwrap_or((stem, "0"));
    is_number(process) && is_number(next)
}
/// Files of a repository, chosen by what is between its name and the extension
/// and by the extension. The name of another one can begin with the same name.
pub(super) fn files_of(
    file: &Path,
    is_wanted: impl Fn(&str, &str) -> bool,
) -> io::Result<Vec<PathBuf>> {
    let mut prefix = file.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    let mut out = vec![];
    for entry in fs::read_dir(directory(file))? {
        let name = entry?.file_name();
        let rest = name.as_encoded_bytes();
        let rest = rest.strip_prefix(prefix.as_encoded_bytes());
        let rest = rest.and_then(|rest| str::from_utf8(rest).ok());
        let parts = rest.and_then(|rest| rest.rsplit_once('.'));
        if parts.is_some_and(|(stem, extension)| is_wanted(stem, extension)) {
            out.push(file.with_file_name(name));
        }
    }
    out.sort();
    Ok(out)
}
/// Whether the packs of a lost database may lie there. The file system decides
/// which spellings are one name. Where it tells nobody what is in a directory,
/// nobody is warned.
pub(super) fn has_packs(file: &Path) -> io::Result<bool> {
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
        let stem = rest.rsplit_once('.').map(|(_, stem)| stem);
        let is_ours = |stem| with_suffix(file, &format!(".{stem}.{PACK}")).try_exists();
        if let Some(stem) = stem.filter(|stem| is_pin(stem)) {
            if is_ours(stem)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
/// The same for what a link leads to and for the link, since versions before
/// 0.8 named packs after it.
pub(super) fn is_lost(file: &Path) -> io::Result<bool> {
    let target = target(file);
    Ok(has_packs(&target)? || target != file && has_packs(file)?)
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
    let what = match is_lost(file)? {
        true => "the database is lost and its packs are there",
        false => "no such file",
    };
    Err(at(io::ErrorKind::NotFound, what, file).into())
}
