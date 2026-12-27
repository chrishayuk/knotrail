#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! A branch can start anywhere in the published past, and nowhere else.
use knotrail::{
    ordered2::{commit, Body, Durability, Edit, Failure, Graph, Repository, Store, Verify},
    Error, Pin,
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
        Repository::create(&self.0.join("graph"), Durability::System).unwrap()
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
        repo.publish(MAIN, &next, &[]).unwrap();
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

#[test]
fn a_changed_past_goes_on_beside_the_one_that_was() {
    let dir = Dir::new("past");
    let (mut repo, mut store) = (dir.create(), Store::new());
    let past = published(&mut repo, &mut store);
    assert_eq!(repo.branch_at("other", past[0], &store).unwrap(), past[0]);
    let other = commit(&store, &[past[0]], &[add(20)]).unwrap();
    repo.publish("other", &other, &[]).unwrap();
    let tips = [(MAIN.into(), past[2]), ("other".into(), other.pin())];
    assert_eq!(repo.branches().unwrap(), tips);

    let store = repo.load(Verify::Now).unwrap();
    assert_eq!((nodes(&store, past[2]), nodes(&store, other.pin())), (3, 2));
    // An existing name keeps its tip.
    assert!(repo.branch_at("other", past[1], &store).is_err());
    assert_eq!(repo.head("other").unwrap(), Some(other.pin()));
}
/// Two writers go on from the same commit. The one that comes second is told so
/// and moves nothing.
#[test]
fn a_second_writer_on_the_same_parent_is_stale() {
    let dir = Dir::new("stale");
    let (mut repo, mut store) = (dir.create(), Store::new());
    let past = published(&mut repo, &mut store);
    let mut late = Repository::open(&dir.0.join("graph"), Durability::System).unwrap();
    let [first, second] = [10, 20].map(|id| commit(&store, &[past[2]], &[add(id)]).unwrap());
    repo.publish(MAIN, &first, &[]).unwrap();
    let refused = late.publish(MAIN, &second, &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
    for repo in [&repo, &late] {
        assert_eq!(repo.head(MAIN).unwrap(), Some(first.pin()));
    }
}
#[test]
fn a_commit_that_was_never_published_starts_no_branch() {
    let dir = Dir::new("trial");
    let (mut repo, mut store) = (dir.create(), Store::new());
    let past = published(&mut repo, &mut store);
    let trial = commit(&store, &[past[0]], &[add(9)]).unwrap();
    let trial = trial.admit(&mut store).unwrap();
    assert!(is_missing(repo.branch_at("trial", trial, &store)));
    assert!(is_missing(repo.branch_at("trial", [7; 32], &store)));
    // The root of the occurrences is there, but it is no commit.
    let state = Graph::open(&store, past[0]).unwrap().state();
    assert!(repo.branch_at("trial", state, &store).is_err());
    assert_eq!(repo.branches().unwrap().len(), 1);
}
#[test]
fn a_compacted_past_can_be_branched_from() {
    let dir = Dir::new("compacted");
    let (mut repo, mut store) = (dir.create(), Store::new());
    let past = published(&mut repo, &mut store);
    repo.compact(&store, &[], LIMIT).unwrap();
    // The store is older than the pack. The repository is asked and not the store.
    repo.branch_at("other", past[1], &store).unwrap();
    // What it starts at is kept by the next compaction.
    repo.compact(&store, &[], LIMIT).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(nodes(&store, past[1]), 2);
}
/// Two repositories, each with all of its history in one pack, and a store that
/// has both. Whoever maps the packs of the first one is not given the second.
fn mixed_up(ours: &Dir, theirs: &Dir) -> (Repository, Store<'static>, Vec<Pin>, Vec<Pin>) {
    let (mut repo, mut store) = (ours.create(), Store::new());
    let past = published(&mut repo, &mut store);
    repo.compact(&store, &[], LIMIT).unwrap();
    let (mut other, mut store) = (theirs.create(), Store::new());
    let root = commit(&store, &[], &[add(50)]).unwrap();
    other.publish(MAIN, &root, &[]).unwrap();
    let root = root.admit(&mut store).unwrap();
    let next = commit(&store, &[root], &[add(51)]).unwrap();
    other.publish(MAIN, &next, &[]).unwrap();
    let foreign = vec![root, next.admit(&mut store).unwrap()];
    other.compact(&store, &[], LIMIT).unwrap();
    let pack = other.packs().unwrap().remove(0).path;
    assert!(repo.load_mapped(|_| fs::read(&pack)).is_err());
    let mut store = repo.load_mapped(fs::read).unwrap();
    store.mount(fs::read(&pack).unwrap()).unwrap();
    (repo, store, past, foreign)
}
/// Otherwise the branch would lead nowhere, and no compaction could ever finish.
#[test]
fn a_pack_of_another_repository_starts_no_branch() {
    let (ours, theirs) = (Dir::new("ours"), Dir::new("theirs"));
    let (mut repo, store, past, foreign) = mixed_up(&ours, &theirs);
    assert_eq!(nodes(&store, foreign[1]), 2);
    for tip in &foreign {
        assert!(is_missing(repo.branch_at("dangling", *tip, &store)));
    }
    let store = repo.load_mapped(fs::read).unwrap();
    repo.branch_at("early", past[0], &store).unwrap();
    repo.compact(&store, &[], LIMIT).unwrap();
    assert_eq!(nodes(&repo.load(Verify::Now).unwrap(), past[0]), 1);
}
/// What such a pack holds counts as nowhere, so a publication brings it along.
#[test]
fn a_publication_relies_on_no_pack_of_another_repository() {
    let (ours, theirs) = (Dir::new("ours-new"), Dir::new("theirs-new"));
    let (mut repo, store, _, foreign) = mixed_up(&ours, &theirs);
    let same = commit(&store, &[], &[add(50)]).unwrap();
    assert_eq!(same.pin(), foreign[0]);
    repo.publish("same", &same, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(nodes(&store, same.pin()), 1);
    repo.compact(&store, &[], LIMIT).unwrap();
}
/// Nor may a merge rest on it, or its branch could not be read any more.
#[test]
fn a_merge_with_a_commit_of_another_repository_is_refused() {
    let (ours, theirs) = (Dir::new("ours-merged"), Dir::new("theirs-merged"));
    let (mut repo, mut store, _, foreign) = mixed_up(&ours, &theirs);
    let mine = commit(&store, &[], &[add(9)]).unwrap();
    let tip = repo.publish("mine", &mine, &[]).unwrap();
    mine.admit(&mut store).unwrap();
    let merged = commit(&store, &[tip, foreign[1]], &[add(10)]).unwrap();
    assert!(is_missing(repo.publish("mine", &merged, &[])));
    assert_eq!(repo.head("mine").unwrap(), Some(tip));
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(nodes(&store, tip), 1);
}
