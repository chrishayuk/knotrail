//! Writes down the system calls with which this thread changes files, on Linux.
//!
//! As in `calls.rs`, the linker prefers these functions to those of the system.
//! The only fault here is a stop.
use libc::{c_char, c_int, c_uint, c_void, off_t, size_t, ssize_t};
use std::cell::Cell;

/// What is written down.
pub mod trace;
use trace::Reach;

/// What can happen at a call.
#[derive(Clone, Copy)]
pub enum Fault {
    /// SIGKILL just before the call.
    Kill,
}
thread_local! {
    /// How many calls to let through before the stop.
    static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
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
/// Run something with a fault at one of its calls, counted from zero.
pub fn with<T>(fault: Fault, at: usize, run: impl FnOnce() -> T) -> (T,) {
    let Fault::Kill = fault;
    LEFT.set(Some(at));
    let out = run();
    LEFT.set(None);
    (out,)
}
/// Every call here begins with this.
fn pass() {
    match LEFT.get() {
        // SAFETY: neither call touches memory.
        Some(0) => unsafe {
            libc::kill(libc::getpid(), libc::SIGKILL);
            loop {
                libc::pause();
            }
        },
        left => LEFT.set(left.map(|left| left - 1)),
    }
}
/// The function of the system behind one of ours, called with these arguments.
macro_rules! system {
    ($name:ident($($arg:ident: $kind:ty),*) -> $out:ty) => {{
        let name = concat!(stringify!($name), "\0");
        let found = libc::dlsym(libc::RTLD_NEXT, name.as_ptr().cast());
        assert!(!found.is_null());
        let system: unsafe extern "C" fn($($kind),*) -> $out = std::mem::transmute(found);
        system($($arg),*)
    }};
}
/// Calls that pass through as they are, and what to write down about one that
/// worked. `out` is what it returned.
macro_rules! noted {
    ($($name:ident($($arg:ident: $kind:ty),*) -> $kind_out:ty, |$out:ident| $note:expr;)*) => {$(
        #[no_mangle]
        unsafe extern "C" fn $name($($arg: $kind),*) -> $kind_out {
            pass();
            let $out = system!($name($($arg: $kind),*) -> $kind_out);
            if $out >= 0 {
                $note;
            }
            $out
        }
    )*};
}
// The names that end in 64 are the same calls. Which one is used depends on how a
// library was built.
noted! {
    write(fd: c_int, bytes: *const c_void, len: size_t) -> ssize_t,
        |out| trace::wrote(fd, bytes, out, None);
    pwrite(fd: c_int, bytes: *const c_void, len: size_t, at: off_t) -> ssize_t,
        |out| trace::wrote(fd, bytes, out, Some(at));
    pwrite64(fd: c_int, bytes: *const c_void, len: size_t, at: off_t) -> ssize_t,
        |out| trace::wrote(fd, bytes, out, Some(at));
    ftruncate(fd: c_int, len: off_t) -> c_int, |out| trace::cut(fd, len);
    ftruncate64(fd: c_int, len: off_t) -> c_int, |out| trace::cut(fd, len);
    unlink(path: *const c_char) -> c_int, |out| trace::unlinked(path);
    rename(from: *const c_char, to: *const c_char) -> c_int, |out| trace::renamed(from, to);
    link(from: *const c_char, to: *const c_char) -> c_int, |out| trace::linked(to);
    linkat(from: c_int, old: *const c_char, to: c_int, new: *const c_char, flags: c_int) -> c_int,
        |out| trace::linked(new);
    copy_file_range(
        from: c_int, at: *mut off_t, to: c_int, to_at: *mut off_t, len: size_t, flags: c_uint
    ) -> ssize_t, |out| trace::copied_on(from, to, out);
    sendfile(to: c_int, from: c_int, at: *mut off_t, len: size_t) -> ssize_t,
        |out| trace::copied_on(from, to, out);
    sendfile64(to: c_int, from: c_int, at: *mut off_t, len: size_t) -> ssize_t,
        |out| trace::copied_on(from, to, out);
}
macro_rules! syncs {
    ($($name:ident)*) => {$(
        /// Linux asks the device to empty its cache with each of them.
        #[no_mangle]
        unsafe extern "C" fn $name(fd: c_int) -> c_int {
            pass();
            let out = match SKIPS_SYNCS.get() {
                true => 0,
                false => system!($name(fd: c_int) -> c_int),
            };
            if out >= 0 {
                trace::synced(fd, Reach::Medium);
            }
            out
        }
    )*};
}
syncs! { fsync fdatasync }
macro_rules! opens {
    ($($name:ident)*) => {$(
        /// The mode is there only if a file may be created. It is passed in a
        /// register like any other argument, so nothing goes wrong without it.
        #[no_mangle]
        #[allow(unknown_lints, invalid_runtime_symbol_definitions)]
        unsafe extern "C" fn $name(path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
            pass();
            let was_there = trace::is_there(path);
            let fd = system!($name(path: *const c_char, flags: c_int, mode: c_uint) -> c_int);
            if fd >= 0 {
                trace::opened(path, flags, was_there);
            }
            fd
        }
    )*};
}
opens! { open open64 }
