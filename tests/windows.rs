#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What has to work on Windows before it counts as supported. Each of these is
//! true on Linux and macOS, where they run with all others. On Windows version
//! 0.10.2 fails some of them: <https://github.com/chrishayuk/knotrail/issues/163>.
#[path = "stored/named.rs"]
mod named;
#[allow(dead_code)]
mod saved;
mod stored;

use knotrail::ordered2::*;
use std::{collections::BTreeSet, ffi::OsString, fs, path::Path};
use stored::*;

fn names(dir: &Path) -> BTreeSet<OsString> {
    let entries = fs::read_dir(dir).unwrap();
    entries.map(|entry| entry.unwrap().file_name()).collect()
}
/// One commit in a repository that is closed again.
fn saved(name: &str, sample: &Sample) -> Scratch {
    let dir = Scratch::new(name);
    let mut repository = Repository::create(&dir.file(), Durability::Device).unwrap();
    repository.publish(MAIN, &sample.first, &[]).unwrap();
    dir
}
fn only_first(sample: &Sample) -> Heads {
    Heads::from([(MAIN.into(), sample.first.pin())])
}

#[test]
fn a_small_commit_is_published_and_read_again() {
    let sample = Sample::new();
    let dir = saved("windows-small", &sample);
    assert_eq!(complete(&dir.file()), only_first(&sample));
}
#[test]
fn a_packed_commit_is_published_and_read_again() {
    let sample = Sample::new();
    let dir = Scratch::new("windows-packed");
    let mut repository = Repository::create(&dir.file(), Durability::Device).unwrap();
    repository.publish_packed(MAIN, &sample.first, &[]).unwrap();
    drop(repository);
    assert_eq!(complete(&dir.file()), only_first(&sample));
}
#[test]
fn a_compacted_repository_is_read_again() {
    let sample = Sample::new();
    let dir = saved("windows-compact", &sample);
    let mut repository = quick(&dir.file()).unwrap();
    repository.compact(&sample.store, &[], LIMIT).unwrap();
    drop(repository);
    assert_eq!(complete(&dir.file()), only_first(&sample));
}
#[test]
fn a_backup_is_read_again() {
    let sample = Sample::new();
    let dir = saved("windows-backup", &sample);
    let copy = backup_in(&dir.0);
    drop(quick(&dir.file()).unwrap().backup(&copy).unwrap());
    assert_eq!(complete(&copy), only_first(&sample));
}
#[test]
fn a_restored_repository_is_read_again() {
    let sample = Sample::new();
    let dir = Scratch::new("windows-restore");
    let branches = [(MAIN.to_string(), sample.first.pin())];
    Repository::restore(&dir.file(), &sample.store, &branches, &[], LIMIT).unwrap();
    assert_eq!(complete(&dir.file()), only_first(&sample));
}
#[test]
fn a_recovered_repository_is_read_again() {
    let sample = Sample::new();
    // Without a pack, so that this shows what the recovery does and not `publish_packed`.
    let dir = saved("windows-recover", &sample);
    let mut repository = quick(&dir.file()).unwrap();
    repository.publish(MAIN, &sample.main, &[]).unwrap();
    drop(repository);
    // Only what is out of order can be recovered.
    named::reorder(&dir.file(), "knotrail_segment", &[1, 0]);
    let to = backup_in(&dir.0);
    drop(Repository::recover(&dir.file(), &to).unwrap());
    let tip = Heads::from([(MAIN.into(), sample.main.pin())]);
    assert_eq!(complete(&to), tip);
}
#[test]
fn looking_leaves_nothing_beside_a_closed_repository() {
    let sample = Sample::new();
    let dir = saved("windows-look", &sample);
    let before = names(&dir.0);
    let found = Repository::look(&dir.file(), check_all).unwrap();
    assert_eq!(found, only_first(&sample));
    assert_eq!(names(&dir.0), before);
}
#[test]
fn looking_works_while_a_writer_has_commits_in_its_log() {
    let sample = Sample::new();
    let dir = Scratch::new("windows-look-open");
    let mut writer = Repository::create(&dir.file(), Durability::Device).unwrap();
    writer.publish(MAIN, &sample.first, &[]).unwrap();
    // From another process, as anybody would who reads beside a writer.
    let test = "looking_works_while_a_writer_has_commits_in_its_log_child";
    let file = dir.file();
    let out = again(test, &[file.to_str().unwrap()]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.contains(&format!("{:?}", only_first(&sample))), "{out}");
}
/// Does nothing unless the test above starts it.
#[test]
fn looking_works_while_a_writer_has_commits_in_its_log_child() {
    if let Some(told) = told() {
        let found = Repository::look(Path::new(&told[0]), check_all).unwrap();
        println!("{found:?}");
    }
}
