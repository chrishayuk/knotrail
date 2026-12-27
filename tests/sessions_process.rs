#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A session is saved, the process ends, and another one goes on.
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{Evolution, Sessions},
    ordered2::{commit, Body, Durability, Edit, Graph, Repository, Store, Verify},
};
use saved::{graph, live, Bytes, Sums, LIMITS, NODES};
use scratch::Scratch;
use std::{
    env,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
/// Tells a copy of a test which repository to go on in, and for how many ticks.
const FILE: &str = "KNOTRAIL_TEST_SESSION_FILE";
const TICKS: &str = "KNOTRAIL_TEST_SESSION_TICKS";
const SAVED: &str = "saved ";
const COPY: &str = "a_copy_goes_on";

/// Its first occurrence takes one use away, so the first tick learns a commit.
fn evolution(store: &mut Store<'_>) -> Evolution<Sums> {
    let tip = graph(store);
    Evolution::new(Sums, &Graph::open(store, tip).unwrap(), LIMITS).unwrap()
}
fn value(tick: u64) -> u64 {
    100 + tick * tick % 17
}
/// What a process does that only has the file: open, go on, save after each tick.
#[test]
fn a_copy_goes_on() {
    let Some(file) = env::var_os(FILE) else {
        return;
    };
    let ticks: u64 = env::var(TICKS).unwrap().parse().unwrap();
    let mut repo = Repository::open(Path::new(&file), Durability::Device).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, ROOMY).unwrap());
    let opened = sessions.open_evolution(&repo, NAME, Sums, &mut store, LIMITS);
    let mut e = opened.unwrap().unwrap();
    e.settle(&store).unwrap();
    assert_eq!(e.session().spent().physical.operations, 0, "ran again");
    for _ in 0..ticks {
        let tick = e.session().ticks();
        e.observe(&mut store, [(1, value(tick))]).unwrap();
        sessions
            .save_evolution_on(&mut repo, NAME, Some("learned"), &mut e)
            .unwrap();
        println!("{SAVED}{}", tick + 1);
    }
}
fn copy(file: &Path, ticks: u64) -> Child {
    Command::new(env::current_exe().unwrap())
        .args(["--exact", COPY, "--nocapture"])
        .env(FILE, file)
        .env(TICKS, ticks.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap()
}
/// Save an evolution before its first tick.
fn begin(file: &Path) {
    let mut store = Store::new();
    let mut e = evolution(&mut store);
    let mut repo = Repository::create(file, Durability::Device).unwrap();
    // The same edits give the same commit, now with all of its content.
    let first = e.session().revision();
    repo.compact(&store, &[first], 9).unwrap();
    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
    sessions
        .save_evolution_on(&mut repo, NAME, Some("learned"), &mut e)
        .unwrap();
}
/// Compare what is in the file with an evolution that never stopped. Returns the
/// number of ticks.
fn check(file: &Path) -> u64 {
    let mut repo = Repository::open(file, Durability::Device).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, ROOMY).unwrap());
    let opened = sessions.open_evolution(&repo, NAME, Sums, &mut store, LIMITS);
    let opened = opened.unwrap().unwrap();
    // Before anything is settled, everything reads as it did when it was saved.
    let session = opened.session();
    let mut own = Store::new();
    let mut cold = evolution(&mut own);
    for tick in 0..session.ticks() {
        cold.observe(&mut own, [(1, value(tick))]).unwrap();
    }
    assert_eq!(live(session), live(cold.session()));
    for tick in 0..session.ticks() {
        let values = |s: &knotrail::compute::Session<Sums>| {
            (1..=NODES)
                .map(|n| s.value(tick, n).copied())
                .collect::<Vec<_>>()
        };
        assert_eq!(values(session), values(cold.session()));
        let commits = [session, cold.session()].map(|s| s.revision_at(tick));
        assert_eq!(commits[0], commits[1]);
    }
    assert_eq!(session.revision(), cold.session().revision());
    assert_eq!(repo.head("learned").unwrap(), Some(session.revision()));
    let row = sessions.look(&repo, NAME).unwrap().unwrap();
    assert_eq!(
        (row.ticks, row.entries),
        (session.ticks(), session.ticks() + 1)
    );
    assert_eq!(row.commit, session.revision());
    repo.check_heads(&store, 1 << 20).unwrap();
    assert_eq!(sessions.rejected(), 0);
    session.ticks()
}
#[test]
fn another_process_goes_on_where_one_ended() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    begin(&file);
    for round in 1..=3 {
        assert!(copy(&file, 4).wait_with_output().unwrap().status.success());
        assert_eq!(check(&file), 4 * round);
    }
}
/// Stops a process, not the power.
#[test]
fn a_killed_process_loses_no_saved_tick() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    begin(&file);
    let mut saved = 0;
    for round in 0..12 {
        let mut child = copy(&file, u64::MAX);
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let lines = lines.map_while(Result::ok);
        let mut ticks = lines.filter_map(|l| l.split_once(SAVED)?.1.parse().ok());
        // However slow the machine is, some saves come first. Then stop it at a
        // moment that has nothing to do with them.
        saved = ticks.nth(round % 3).unwrap();
        thread::sleep(Duration::from_millis(round as u64 * 7 % 45));
        child.kill().unwrap();
        saved = ticks.last().unwrap_or(saved);
        child.wait().unwrap();
        // The last save can finish just before it is reported.
        let found = check(&file);
        assert!((saved..=saved + 1).contains(&found), "{found} {saved}");
        saved = found;
    }
    assert!(saved > 12, "{saved}");
}
/// A commit that somebody publishes meanwhile does not disturb the session.
#[test]
fn others_publish_beside_a_saved_session() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    begin(&file);
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let edit = Edit::PutNode(77, Body::new("Sum", 1, &[]).unwrap());
    let other = commit(&Store::new(), &[], &[edit]).unwrap();
    repo.publish("other", &other, &[]).unwrap();
    assert!(copy(&file, 2).wait_with_output().unwrap().status.success());
    assert_eq!(check(&file), 2);
    assert_eq!(repo.head("other").unwrap(), Some(other.pin()));
}
