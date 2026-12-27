#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! No publication rests on a pack that the caller mapped by mistake.
use knotrail::{
    ordered2::{commit, Body, Durability, Edit, Failure, Graph, Repository, Store, Verify},
    snapshot::{Error, Pin},
};
use std::{env, fs, path::PathBuf, process};

const MAIN: &str = "main";
const LIMIT: usize = 1 << 20;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-branch-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn create(&self) -> Repository {
        Repository::open_with(&self.0.join("graph"), Durability::System).unwrap()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn add(id: u64) -> Edit {
    Edit::PutNode(id, Body::new("Op", id, &[]).unwrap())
}
/// Three commits on the main branch, each with one more occurrence.
fn published(repo: &mut Repository, store: &mut Store<'_>) -> Vec<Pin> {
    let mut past: Vec<Pin> = vec![];
    for id in 1..=3 {
        let parents: Vec<Pin> = past.last().copied().into_iter().collect();
        let next = commit(store, &parents, &[add(id)]).unwrap();
        repo.publish(MAIN, &next).unwrap();
        past.push(next.admit(store).unwrap());
    }
    past
}
fn nodes(store: &Store<'_>, commit: Pin) -> usize {
    Graph::open(store, commit).unwrap().nodes().unwrap().len()
}
fn is_missing<T>(result: Result<T, Failure>) -> bool {
    matches!(result, Err(Failure::Graph(Error::Missing)))
}

/// Two repositories, each with all of its history in one pack. Whoever maps the
/// packs of the first one gets that of the second.
fn mixed_up(ours: &Dir, theirs: &Dir) -> (Repository, Store<'static>, Vec<Pin>, Vec<Pin>) {
    let (mut repo, mut store) = (ours.create(), Store::new());
    let past = published(&mut repo, &mut store);
    repo.compact(&store, LIMIT).unwrap();
    let (mut other, mut store) = (theirs.create(), Store::new());
    let root = commit(&store, &[], &[add(50)]).unwrap();
    other.publish(MAIN, &root).unwrap();
    let root = root.admit(&mut store).unwrap();
    let next = commit(&store, &[root], &[add(51)]).unwrap();
    other.publish(MAIN, &next).unwrap();
    let foreign = vec![root, next.admit(&mut store).unwrap()];
    other.compact(&store, LIMIT).unwrap();
    let pack = other.packs().unwrap().remove(0).path;
    let store = repo.load_mapped(|_| fs::read(&pack)).unwrap();
    (repo, store, past, foreign)
}
/// What such a pack holds counts as nowhere, so a publication brings it along.
#[test]
fn a_publication_relies_on_no_pack_of_another_repository() {
    let (ours, theirs) = (Dir::new("ours-new"), Dir::new("theirs-new"));
    let (mut repo, store, _, foreign) = mixed_up(&ours, &theirs);
    let same = commit(&store, &[], &[add(50)]).unwrap();
    assert_eq!(same.pin(), foreign[0]);
    repo.publish("same", &same).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(nodes(&store, same.pin()), 1);
    repo.compact(&store, LIMIT).unwrap();
}
/// Nor may a merge rest on it, or its branch could not be read any more.
#[test]
fn a_merge_with_a_commit_of_another_repository_is_refused() {
    let (ours, theirs) = (Dir::new("ours-merged"), Dir::new("theirs-merged"));
    let (mut repo, mut store, _, foreign) = mixed_up(&ours, &theirs);
    let mine = commit(&store, &[], &[add(9)]).unwrap();
    let tip = repo.publish("mine", &mine).unwrap();
    mine.admit(&mut store).unwrap();
    let merged = commit(&store, &[tip, foreign[1]], &[add(10)]).unwrap();
    assert!(is_missing(repo.publish("mine", &merged)));
    assert_eq!(repo.head("mine").unwrap(), Some(tip));
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(nodes(&store, tip), 1);
}
