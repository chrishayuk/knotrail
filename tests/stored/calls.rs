//! Stops this process, or fails, at any system call that changes a file.
//!
//! The linker prefers these functions to those of the system, for SQLite and for
//! the standard library alike. So the engine that is tested is not changed. Only
//! the thread that asks for a fault gets one.
use libc::{c_char, c_int, c_uint, c_void, off_t, size_t, ssize_t};
use std::cell::{Cell, RefCell};

/// The same calls can be written down, with all that they change.
pub mod trace;
use trace::Reach;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Only list the calls.
    None,
    /// SIGKILL just before the call.
    Kill,
    /// SIGKILL after half of what the call writes.
    Tear,
    /// The call fails once with this error.
    Fail(c_int),
    /// The call writes half, and it and all later ones fail with this error.
    FailFrom(c_int),
    /// This call and all later ones of the same name fail with this error.
    FailAlike(c_int),
    /// The call writes another first byte than it was told, and says nothing.
    Garble,
    /// Somebody removes a file just before the call.
    Lose(&'static str),
}
thread_local! {
    static ARMED: Cell<Option<(Fault, usize)>> = const { Cell::new(None) };
    static CALLS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static SKIPS_SYNCS: Cell<bool> = const { Cell::new(false) };
}
/// Let every sync of this thread succeed at once and do nothing. For files that
/// nobody needs after the test.
pub fn without_syncs<T>(run: impl FnOnce() -> T) -> T {
    SKIPS_SYNCS.set(true);
    let out = run();
    SKIPS_SYNCS.set(false);
    out
}
unsafe extern "C" fn no_sync(_: c_int) -> c_int {
    0
}
/// Run something with a fault at one of its calls, counted from zero. Returns
/// the names of the calls too.
pub fn with<T>(fault: Fault, at: usize, run: impl FnOnce() -> T) -> (T, Vec<&'static str>) {
    CALLS.take();
    ARMED.set(Some((fault, at)));
    let out = run();
    ARMED.set(None);
    (out, CALLS.take())
}
/// Do something that is not part of what is tested.
pub fn aside(run: impl FnOnce()) {
    let armed = ARMED.take();
    run();
    ARMED.set(armed);
}
enum Verdict {
    Go,
    Fail(c_int),
    /// Do half. Then stop, or fail from now on.
    Half(Option<c_int>),
}
fn stop() -> ! {
    // SAFETY: neither call touches memory.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGKILL);
        loop {
            libc::pause();
        }
    }
}
fn judge(name: &'static str, writes: bool) -> Verdict {
    let Some((fault, at)) = ARMED.get() else {
        return Verdict::Go;
    };
    let now = CALLS.with_borrow_mut(|calls| {
        calls.push(name);
        calls.len() - 1
    });
    match fault {
        Fault::Kill if now == at => stop(),
        Fault::Lose(path) if now == at => {
            aside(|| std::fs::remove_file(path).unwrap());
            Verdict::Go
        }
        Fault::Tear if now == at && writes => Verdict::Half(None),
        Fault::Fail(error) if now == at => Verdict::Fail(error),
        Fault::FailFrom(error) if now == at && writes => Verdict::Half(Some(error)),
        Fault::FailFrom(error) if now >= at => Verdict::Fail(error),
        Fault::FailAlike(error) if now >= at && is_same(at, name) => Verdict::Fail(error),
        _ => Verdict::Go,
    }
}
/// Whether the next call is the one to be changed.
fn is_garbled() -> bool {
    let next = CALLS.with_borrow(Vec::len);
    matches!(ARMED.get(), Some((Fault::Garble, at)) if at == next)
}
fn is_same(at: usize, name: &str) -> bool {
    CALLS.with_borrow(|calls| calls[at] == name)
}
fn fail(error: c_int) -> c_int {
    // SAFETY: the system gives each thread its own valid location.
    unsafe { *libc::__error() = error };
    -1
}
/// The function of the system behind one of ours.
macro_rules! system {
    ($name:ident as $kind:ty) => {{
        let name = concat!(stringify!($name), "\0");
        let found = libc::dlsym(libc::RTLD_NEXT, name.as_ptr().cast());
        assert!(!found.is_null());
        std::mem::transmute::<*mut c_void, $kind>(found)
    }};
}
/// Calls whose arguments pass through as they are, and what to write down about
/// one that worked.
macro_rules! plain {
    ($($name:ident($($arg:ident: $kind:ty),*) => $note:expr;)*) => {$(
        #[no_mangle]
        unsafe extern "C" fn $name($($arg: $kind),*) -> c_int {
            match judge(stringify!($name), false) {
                Verdict::Go => {
                    let system = system!($name as unsafe extern "C" fn($($kind),*) -> c_int);
                    let out = system($($arg),*);
                    if out >= 0 {
                        $note;
                    }
                    out
                }
                Verdict::Fail(error) => fail(error),
                Verdict::Half(_) => unreachable!(),
            }
        }
    )*};
}
plain! {
    ftruncate(fd: c_int, len: off_t) => trace::cut(fd, len);
    unlink(path: *const c_char) => trace::unlinked(path);
    rename(from: *const c_char, to: *const c_char) => trace::renamed(from, to);
    link(from: *const c_char, to: *const c_char) => trace::linked(to);
    linkat(from: c_int, old: *const c_char, to: c_int, new: *const c_char, flags: c_int)
        => trace::linked(new);
    fclonefileat(from: c_int, dir: c_int, to: *const c_char, flags: u32) => trace::cloned(to);
    fcopyfile(from: c_int, to: c_int, state: *mut c_void, flags: u32) => trace::copied(from, to);
}
#[no_mangle]
unsafe extern "C" fn fsync(fd: c_int) -> c_int {
    if let Verdict::Fail(error) = judge("fsync", false) {
        return fail(error);
    }
    let system: unsafe extern "C" fn(c_int) -> c_int = match SKIPS_SYNCS.get() {
        true => no_sync,
        false => system!(fsync as unsafe extern "C" fn(c_int) -> c_int),
    };
    let out = system(fd);
    if out >= 0 {
        trace::synced(fd, Reach::Device);
    }
    out
}
fn written(name: &'static str, len: size_t, go: impl Fn(size_t) -> ssize_t) -> ssize_t {
    match judge(name, true) {
        Verdict::Go => go(len),
        Verdict::Fail(error) => fail(error) as ssize_t,
        Verdict::Half(None) => {
            go(len / 2);
            stop()
        }
        Verdict::Half(Some(error)) if len < 2 => fail(error) as ssize_t,
        Verdict::Half(Some(_)) => go(len / 2),
    }
}
#[no_mangle]
unsafe extern "C" fn write(fd: c_int, bytes: *const c_void, len: size_t) -> ssize_t {
    let system = system!(write as unsafe extern "C" fn(c_int, *const c_void, size_t) -> ssize_t);
    let mut other = vec![];
    let mut bytes = bytes;
    if is_garbled() && len > 0 {
        other.extend_from_slice(std::slice::from_raw_parts(bytes.cast::<u8>(), len));
        other[0] ^= 1;
        bytes = other.as_ptr().cast();
    }
    written("write", len, |len| {
        let out = system(fd, bytes, len);
        trace::wrote(fd, bytes, out, None);
        out
    })
}
#[no_mangle]
unsafe extern "C" fn pwrite(fd: c_int, bytes: *const c_void, len: size_t, at: off_t) -> ssize_t {
    let system =
        system!(pwrite as unsafe extern "C" fn(c_int, *const c_void, size_t, off_t) -> ssize_t);
    written("pwrite", len, |len| {
        let out = system(fd, bytes, len, at);
        trace::wrote(fd, bytes, out, Some(at));
        out
    })
}
/// Rust cannot define a function with variable arguments. On this processor and
/// system they are on the stack, which is where a ninth argument is.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn fcntl(
    fd: c_int,
    command: c_int,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    argument: usize,
) -> c_int {
    let verdict = match command {
        libc::F_FULLFSYNC => judge("full sync", false),
        libc::F_BARRIERFSYNC => judge("barrier", false),
        _ => Verdict::Go,
    };
    match verdict {
        Verdict::Fail(error) => fail(error),
        _ => {
            let system = system!(fcntl as unsafe extern "C" fn(c_int, c_int, ...) -> c_int);
            let is_sync = [libc::F_FULLFSYNC, libc::F_BARRIERFSYNC].contains(&command);
            let out = match is_sync && SKIPS_SYNCS.get() {
                true => 0,
                false => system(fd, command, argument),
            };
            match command {
                libc::F_FULLFSYNC if out >= 0 => trace::synced(fd, Reach::Medium),
                libc::F_BARRIERFSYNC if out >= 0 => trace::synced(fd, Reach::Device),
                _ => {}
            }
            out
        }
    }
}
/// Rust 1.101 refuses any other signature for `open`. This one fits how the
/// arguments arrive here, and only here: this file is built for macOS on
/// arm64 alone. Older versions do not know that lint.
#[no_mangle]
#[allow(unknown_lints, invalid_runtime_symbol_definitions)]
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn open(
    path: *const c_char,
    flags: c_int,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    mode: c_uint,
) -> c_int {
    match judge("open", false) {
        Verdict::Fail(error) => fail(error),
        _ => {
            let system = system!(open as unsafe extern "C" fn(*const c_char, c_int, ...) -> c_int);
            let was_there = trace::is_there(path);
            let fd = system(path, flags, mode);
            if fd >= 0 {
                trace::opened(path, flags, was_there);
            }
            fd
        }
    }
}
