#![cfg(all(
    feature = "compute",
    feature = "sqlite",
    any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_env = "gnu")
    )
))]
//! What is left after a **simulated** loss of power. No power is cut here, and
//! nothing is said about a real device. Each test does some work, writes down
//! every call that changes a file, works out what a disk could hold if the power
//! failed after any of them, and opens each of these states.
//!
//! [`stored/power.rs`](stored/power.rs) says what the disk of this simulation does
//! and what it does not model.
//!
//! Two devices are tried. One keeps whatever was synced. The other has a cache
//! that only `F_FULLFSYNC` empties, as on macOS. On the first nothing that was
//! acknowledged may be missing. On the second that holds for `Durability::Device`
//! and for saved sessions, whose repository has it here. With `Durability::System`
//! the newest steps may be lost there, and only those since the log was last moved
//! to the database. What is found must then be an earlier state, complete and
//! without an error.
//!
//! These tests open tens of thousands of files and are run by hand, before a
//! release and after a change to what is written or synced. See `docs/releasing.md`.
#[allow(dead_code)]
#[cfg_attr(target_os = "macos", path = "stored/calls.rs")]
#[cfg_attr(target_os = "linux", path = "stored/calls_linux.rs")]
mod calls;
#[path = "stored/power.rs"]
mod power;
#[allow(dead_code)]
mod saved;
mod stored;
#[path = "stored/works.rs"]
mod works;

use calls::trace::{self, Op, Reach, Synced, Trace};
use knotrail::ordered2::Durability;
use power::{all_done, each_state, Device, State};
use std::{collections::BTreeMap, fs};
use stored::*;
use works::{History, Look, Saves, Saving, Step, Work};

/// Whether acknowledged work may be missing. An error is never allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Promise {
    KeepsAll,
    MayGoBack,
}
/// How the states turned out.
#[derive(Debug, Default)]
struct Count {
    states: usize,
    /// How often each step was the last one that was there.
    found: BTreeMap<usize, usize>,
    /// Acknowledged and lost, by how many steps.
    back: BTreeMap<usize, usize>,
}
/// How many random choices to add wherever there are too many to try them all.
const SOME: usize = 2;
const MORE: usize = 60;
/// One in so many states is also worked on until all steps are done.
const GOES_ON: usize = 3;
/// SQLite trusts this file only while somebody has the database open. After a loss
/// of power it can hold anything.
static LOST_INDEX: [u8; 32 << 10] = [0xA5; 32 << 10];

/// Do the work once and write down its calls.
fn traced(work: &dyn Work) -> Trace {
    // SQLite does some things only once in a process.
    work.act(&work.files().copy("warm").0);
    let scratch = work.files().copy("traced");
    let ((), trace) = trace::record(&scratch.0, || work.act(&scratch.0));
    let is_same = all_done(&trace).content() == trace::Files::read(&scratch.0).content();
    assert!(is_same, "the trace misses something");
    let done = trace.ops.iter().filter(|op| **op == Op::Done).count();
    assert_eq!(done, work.steps());
    trace
}
/// Put the files of a state into a directory, some with a useless index.
fn found(state: &State, has_index: bool) -> Scratch {
    let scratch = Scratch::new("power");
    for (name, bytes) in state.files.content() {
        fs::write(scratch.0.join(name), bytes).unwrap();
        if has_index && name.ends_with("-wal") {
            let index = name.replace("-wal", "-shm");
            fs::write(scratch.0.join(index), LOST_INDEX).unwrap();
        }
    }
    scratch
}
/// Open every state that this device could be in.
fn cut(
    work: &dyn Work,
    trace: &Trace,
    device: Device,
    promise: Promise,
    more: usize,
) -> Result<Count, String> {
    let (mut count, last) = (Count::default(), work.steps());
    each_state(trace, device, more, |state| {
        let scratch = found(&state, count.states % 2 == 1);
        count.states += 1;
        let (done, next) = (state.done, (state.done + 1).min(last));
        let bad = |what: String| Err(format!("{what}, with {done} done: {}", state.story));
        let step = match work.look(&scratch.0) {
            Look::Step(step) => step,
            Look::Refused(why) => return bad(format!("refused ({why})")),
            Look::Damaged(what) => return bad(format!("damaged without an error ({what})")),
        };
        if step > next {
            return bad(format!("step {step} was not begun"));
        }
        let least = match promise {
            Promise::KeepsAll => done,
            Promise::MayGoBack => work.safe(done),
        };
        if step < least {
            return bad(format!("only step {step} is there"));
        }
        if step < done {
            *count.back.entry(done - step).or_default() += 1;
        }
        *count.found.entry(step).or_default() += 1;
        // Whoever finds it can go on.
        if count.states % GOES_ON != 0 {
            return Ok(());
        }
        match work.go_on(&scratch.0, step) {
            Look::Step(step) if step == last => Ok(()),
            other => bad(format!("from step {step} it goes on to {other:?}")),
        }
    })?;
    Ok(count)
}
fn try_all(work: &dyn Work, device: Device, promise: Promise, more: usize) {
    let trace = traced(work);
    let count = calls::without_syncs(|| cut(work, &trace, device, promise, more));
    let count = count.unwrap_or_else(|e| panic!("{e}"));
    let calls = trace.ops.len() - work.steps();
    println!("{}, {device:?}: {calls} calls, {count:?}", work.name());
    assert!(count.states > 0);
}
/// Nothing that was acknowledged is missing. Without an ordinary sync there is no
/// difference between the devices.
fn keeps_all(work: &dyn Work, more: usize) {
    let is_ordinary = |op: &Op| matches!(op, Op::Sync { reach, .. } if *reach == Reach::Device);
    if traced(work).ops.iter().any(is_ordinary) {
        try_all(work, Device::KeepsSynced, Promise::KeepsAll, more);
    }
    try_all(work, Device::HasCache, Promise::KeepsAll, more);
}
fn on_device(steps: &[Step]) -> History {
    History::new(Durability::Device, steps)
}
fn on_system(steps: &[Step]) -> History {
    History::new(Durability::System, steps)
}
const CREATE: [Step; 3] = [Step::Create, Step::Import, Step::Branch];
/// The caller deletes the old packs as soon as it may.
const COMPACT: [Step; 2] = [Step::Compact, Step::Sweep];
/// Into the dense form, on from there and back.
#[cfg(feature = "dense")]
const DENSE: [Step; 6] = [
    Step::CompactDense,
    Step::Sweep,
    Step::Next,
    Step::Backup,
    Step::Compact,
    Step::Sweep,
];
/// Commits written as changes, a copy of them, and all of it into one pack.
#[cfg(feature = "dense")]
const CHANGES: [Step; 7] = [
    Step::CompactDense,
    Step::Later,
    Step::Later,
    Step::Backup,
    Step::Later,
    Step::CompactDense,
    Step::Sweep,
];
/// The log is moved to the database twice, begun anew over the old one, removed
/// and made again.
const LIFE: [Step; 11] = [
    Step::Create,
    Step::Import,
    Step::Branch,
    Step::Main,
    Step::Checkpoint,
    Step::Side,
    Step::Compact,
    Step::Sweep,
    Step::Reopen,
    Step::Next,
    Step::Backup,
];

#[test]
#[ignore = "by hand, before a release"]
fn a_publication_is_there_once_it_was_acknowledged() {
    keeps_all(&on_device(&[Step::Next]), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_packed_publication_is_there_once_it_was_acknowledged() {
    keeps_all(&on_device(&[Step::NextPacked]), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn sixteen_segments_are_joined_or_all_there() {
    let work = on_device(&[Step::Join]);
    assert!(work.has_joined());
    keeps_all(&work, SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn rows_of_the_caller_are_there_with_the_head_or_not_at_all() {
    keeps_all(&on_device(&[Step::Rows]), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_store_that_closes_the_database_last_loses_nothing() {
    keeps_all(&on_device(&[Step::Next, Step::Lend]), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_compaction_loses_nothing() {
    keeps_all(&on_device(&COMPACT), SOME);
}
#[cfg(feature = "dense")]
#[test]
#[ignore = "by hand, before a release"]
fn a_dense_compaction_loses_nothing() {
    keeps_all(&on_device(&DENSE), SOME);
    try_all(
        &on_system(&DENSE),
        Device::KeepsSynced,
        Promise::KeepsAll,
        SOME,
    );
    try_all(
        &on_system(&DENSE),
        Device::HasCache,
        Promise::MayGoBack,
        SOME,
    );
}
#[cfg(feature = "dense")]
#[test]
#[ignore = "by hand, before a release"]
fn commits_written_as_changes_are_there_once_acknowledged() {
    let work = on_device(&CHANGES);
    assert!(work.has_changes());
    keeps_all(&work, SOME);
}
#[cfg(feature = "dense")]
#[test]
#[ignore = "by hand, before a release"]
fn commits_written_as_changes_only_go_back_without_a_sync_of_the_device() {
    let work = on_system(&CHANGES);
    assert!(work.has_changes());
    try_all(&work, Device::KeepsSynced, Promise::KeepsAll, SOME);
    try_all(&work, Device::HasCache, Promise::MayGoBack, SOME);
}
/// Large commits as changes, made ready before others have to wait.
#[cfg(feature = "dense")]
const READY: [Step; 4] = [
    Step::CompactDense,
    Step::LaterPacked,
    Step::LaterPacked,
    Step::Sweep,
];
#[cfg(feature = "dense")]
#[test]
#[ignore = "by hand, before a release"]
fn large_commits_made_ready_are_there_once_acknowledged() {
    keeps_all(&on_device(&READY), SOME);
    for (device, promise) in [
        (Device::KeepsSynced, Promise::KeepsAll),
        (Device::HasCache, Promise::MayGoBack),
    ] {
        try_all(&on_system(&READY), device, promise, SOME);
    }
}
/// A new repository that begins with a compact import, and goes on from there.
#[cfg(feature = "dense")]
const IMPORTED: [Step; 4] = [
    Step::Create,
    Step::ImportDense,
    Step::LaterPacked,
    Step::Later,
];
#[cfg(feature = "dense")]
#[test]
#[ignore = "by hand, before a release"]
fn a_compact_import_is_there_once_acknowledged() {
    keeps_all(&on_device(&IMPORTED), SOME);
    for (device, promise) in [
        (Device::KeepsSynced, Promise::KeepsAll),
        (Device::HasCache, Promise::MayGoBack),
    ] {
        try_all(&on_system(&IMPORTED), device, promise, SOME);
    }
}
#[test]
#[ignore = "by hand, before a release"]
fn a_backup_is_complete_or_has_no_name() {
    // It is safe whatever the durability of what is copied.
    keeps_all(&on_device(&[Step::Backup]), SOME);
    keeps_all(&on_system(&[Step::Backup]), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_new_repository_is_there_with_all_that_was_published() {
    keeps_all(&on_device(&CREATE), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_whole_history_keeps_every_step() {
    keeps_all(&on_device(&LIFE), SOME);
}
/// In a repository that has some already, and in one without a session.
#[test]
#[ignore = "by hand, before a release"]
fn a_saved_session_is_there_once_it_was_acknowledged() {
    keeps_all(&Saving::new(Saves::Sessions, 2, 1), SOME);
    keeps_all(&Saving::new(Saves::Sessions, 0, 3), SOME);
}
#[test]
#[ignore = "by hand, before a release"]
fn a_saved_evolution_is_there_once_it_was_acknowledged() {
    keeps_all(&Saving::new(Saves::Evolutions, 2, 1), SOME);
    keeps_all(&Saving::new(Saves::Evolutions, 0, 3), SOME);
}
/// What `Durability::System` may lose, and no more.
fn system(more: usize) {
    for steps in [&[Step::Next][..], &COMPACT] {
        let work = on_system(steps);
        try_all(&work, Device::KeepsSynced, Promise::KeepsAll, more);
    }
    for steps in [
        &[Step::Next][..],
        &[Step::Join],
        &[Step::Rows],
        &COMPACT,
        &LIFE,
    ] {
        let work = on_system(steps);
        try_all(&work, Device::HasCache, Promise::MayGoBack, more);
    }
}
#[test]
#[ignore = "by hand, before a release"]
fn a_system_repository_only_goes_back_and_only_if_the_device_has_a_cache() {
    system(SOME);
}
#[test]
#[ignore = "takes long"]
fn the_same_with_many_more_states() {
    for steps in [&[Step::Next][..], &[Step::NextPacked], &COMPACT, &LIFE] {
        keeps_all(&on_device(steps), MORE);
    }
    keeps_all(&on_system(&[Step::Backup]), MORE);
    for what in [Saves::Sessions, Saves::Evolutions] {
        keeps_all(&Saving::new(what, 2, 1), MORE);
        keeps_all(&Saving::new(what, 0, 3), MORE);
    }
    system(MORE);
}
/// The same work as if the engine had left out some syncs, or asked for less.
#[test]
#[ignore = "by hand, before a release"]
fn a_sync_that_is_missing_is_noticed() {
    let works: [Box<dyn Work>; 3] = [
        Box::new(on_device(&[Step::NextPacked])),
        Box::new(on_device(&[Step::Backup])),
        Box::new(Saving::new(Saves::Sessions, 0, 2)),
    ];
    type Change = fn(Synced, Reach) -> Option<Reach>;
    let changes: [(&str, Change); 3] = [
        ("no sync of names", |what, reach| {
            (what != Synced::Names).then_some(reach)
        }),
        ("no sync of files", |what, reach| {
            (what == Synced::Names).then_some(reach)
        }),
        ("only ordinary syncs", |_, _| Some(Reach::Device)),
    ];
    for work in &works {
        for (name, change) in changes {
            let trace = traced(&**work);
            let changed = |op| match op {
                Op::Sync { what, reach } => {
                    change(what, reach).map(|reach| Op::Sync { what, reach })
                }
                op => Some(op),
            };
            let ops = trace.ops.into_iter().filter_map(changed).collect();
            let trace = Trace { ops, ..trace };
            let cut = || cut(&**work, &trace, Device::HasCache, Promise::KeepsAll, SOME);
            let out = calls::without_syncs(cut);
            assert!(out.is_err(), "{} with {name}: {out:?}", work.name());
        }
    }
}
/// A caller may delete the old packs once `compact` returns. So with
/// `Durability::System` too the compaction must not be lost afterwards. Without the
/// last sync before it returns, it can be, and then the earlier state cannot be
/// read. On Linux the commit itself is safe.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "by hand, before a release"]
fn a_compaction_that_can_be_undone_is_noticed() {
    let work = on_system(&COMPACT);
    let mut trace = traced(&work);
    let done = trace.ops.iter().position(|op| *op == Op::Done).unwrap();
    let is_sync = |op: &Op| matches!(op, Op::Sync { .. });
    let last = trace.ops[..done].iter().rposition(is_sync).unwrap();
    trace.ops.remove(last);
    let (mut unread, device) = (0, Device::HasCache);
    calls::without_syncs(|| {
        each_state(&trace, device, SOME, |state| -> Result<(), ()> {
            let look = work.look(&found(&state, false).0);
            let is_unread = matches!(&look, Look::Refused(why) if why.contains("a pack cannot be"));
            unread += usize::from(is_unread);
            Ok(())
        })
    })
    .unwrap();
    println!("{unread} states without the old packs and without the compaction");
    assert!(unread > 0);
}

/// The caller may delete the packs of an index that was dropped. So that must not be undone,
/// also where the durability promises less.
#[cfg(feature = "dense")]
#[test]
fn an_index_that_was_dropped_is_not_named_again() {
    let steps = [Step::Uses, Step::CompactDense, Step::DropIndex, Step::Sweep];
    keeps_all(&on_device(&steps), SOME);
    for (device, promise) in [
        (Device::KeepsSynced, Promise::KeepsAll),
        (Device::HasCache, Promise::MayGoBack),
    ] {
        try_all(&on_system(&steps), device, promise, SOME);
    }
}
#[cfg(feature = "dense")]
#[test]
fn an_index_that_is_dropped_and_built_again_survives() {
    // With changes of that index in segments, which are written again without it.
    let steps = [
        Step::Uses,
        Step::CompactDense,
        Step::Uses,
        Step::DropIndex,
        Step::Sweep,
        // No use changes, so it can be written without the index. Otherwise building it
        // would lead back to what was there before.
        Step::Later,
        Step::BuildIndex,
    ];
    keeps_all(&on_device(&steps), SOME);
    try_all(
        &on_system(&steps),
        Device::HasCache,
        Promise::MayGoBack,
        SOME,
    );
}
