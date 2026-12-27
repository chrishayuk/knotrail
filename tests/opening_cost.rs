#![cfg(all(
    feature = "ordered2",
    feature = "sqlite",
    target_os = "macos",
    target_arch = "aarch64"
))]
//! How many bytes opening a repository reads, and how many publishing writes,
//! counted at the system calls of this process. What the system keeps in
//! memory counts as read, so the numbers do not depend on what ran before.
//!
//! ```sh
//! KNOTRAIL_COMMITS=200,2000,20000 cargo test --release --all-features \
//!   --test opening_cost -- --ignored --nocapture
//! ```
mod stored;

use knotrail::{ordered2::*, Pin};
use libc::{c_int, c_void, off_t, size_t, ssize_t};
use std::{cell::Cell, env, fs, path::Path, time::Instant};
use stored::*;

thread_local! {
    static READ: Cell<u64> = const { Cell::new(0) };
    static WRITTEN: Cell<u64> = const { Cell::new(0) };
}
fn count(to: &'static std::thread::LocalKey<Cell<u64>>, done: ssize_t) -> ssize_t {
    // A thread that ends has nothing to count any more.
    let _ = to.try_with(|sum| sum.set(sum.get() + u64::try_from(done).unwrap_or(0)));
    done
}
macro_rules! counted {
    ($($sum:ident $name:ident($($arg:ident: $kind:ty),*);)*) => {$(
        #[no_mangle]
        unsafe extern "C" fn $name($($arg: $kind),*) -> ssize_t {
            type System = unsafe extern "C" fn($($kind),*) -> ssize_t;
            let name = concat!(stringify!($name), "\0");
            let found = libc::dlsym(libc::RTLD_NEXT, name.as_ptr().cast());
            assert!(!found.is_null());
            let system = std::mem::transmute::<*mut c_void, System>(found);
            count(&$sum, system($($arg),*))
        }
    )*};
}
counted! {
    READ read(fd: c_int, bytes: *mut c_void, len: size_t);
    READ pread(fd: c_int, bytes: *mut c_void, len: size_t, at: off_t);
    WRITTEN write(fd: c_int, bytes: *const c_void, len: size_t);
    WRITTEN pwrite(fd: c_int, bytes: *const c_void, len: size_t, at: off_t);
}
struct Cost {
    read: u64,
    written: u64,
    ms: f64,
}
fn cost<T>(run: impl FnOnce() -> T) -> (T, Cost) {
    let (read, written, start) = (READ.get(), WRITTEN.get(), Instant::now());
    let out = run();
    let cost = Cost {
        read: READ.get() - read,
        written: WRITTEN.get() - written,
        ms: start.elapsed().as_secs_f64() * 1e3,
    };
    (out, cost)
}
/// Commits that each change one of the occurrences.
fn publish(file: &Path, commits: u64) -> (Pin, u64) {
    let mut repo = Repository::create(file, Durability::System).unwrap();
    let mut store = Store::new();
    let nodes: Vec<_> = (1..=NODES).map(|id| put(id, 0)).collect();
    let mut content = 0;
    let mut tip: Option<Pin> = None;
    for n in 0..commits {
        let change = [put(1 + n * 7 % NODES, n as i64)];
        let edits = if n == 0 { &nodes[..] } else { &change };
        let next = commit(&store, tip.as_slice(), edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        content += next.segment().bytes().len() as u64;
        tip = Some(next.admit(&mut store).unwrap());
    }
    (tip.unwrap(), content)
}
/// What opening and loading read must not grow with the history.
#[test]
fn opening_reads_as_much_after_many_commits_as_after_few() {
    for commits in [40, 400] {
        let scratch = Scratch::new("opening");
        publish(&scratch.file(), commits);
        let (repo, opening) = cost(|| quick(&scratch.file()).unwrap());
        let (_store, loading) = cost(|| repo.load_mapped(fs::read).unwrap());
        let read = opening.read + loading.read;
        assert!(0 < read && read < 100_000, "{commits}: {read}");
    }
}
#[test]
#[ignore = "a measurement, see above"]
fn opening_after_many_small_commits() {
    let sizes = env::var("KNOTRAIL_COMMITS").unwrap_or("200,2000".into());
    println!("commits, content, written, file, step: bytes read, bytes written, ms");
    for commits in sizes.split(',').map(|n| n.parse().unwrap()) {
        let scratch = Scratch::new("opening");
        let ((tip, content), making) = cost(|| publish(&scratch.file(), commits));
        let size = fs::metadata(scratch.file()).unwrap().len();
        println!("{commits}, {content}, {}, {size}", making.written);
        let show = |step: &str, cost: Cost| {
            println!("  {step}: {}, {}, {:.1}", cost.read, cost.written, cost.ms);
        };
        let (mut repo, opening) = cost(|| quick(&scratch.file()).unwrap());
        show("open", opening);
        let (mut store, loading) = cost(|| repo.load_mapped(fs::read).unwrap());
        show("load", loading);
        let (_, reading) = cost(|| {
            let graph = Graph::open(&store, tip).unwrap();
            assert!(graph.get(5).is_ok());
        });
        show("first occurrence", reading);
        let (next, making) = cost(|| commit(&store, &[tip], &[put(3, -1)]).unwrap());
        show("first commit prepared", making);
        let (_, publishing) = cost(|| repo.publish(MAIN, &next, &[]).unwrap());
        show("first publication", publishing);
        let tip = next.admit(&mut store).unwrap();
        let (_, auditing) = cost(|| audit(&store, tip).unwrap());
        show("audit of the tip", auditing);
    }
}
