#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Visiting a graph that lies in a repository: what it finds, what it keeps, and where it
//! ends if something is damaged.
use knotrail::{ordered2::*, Error, Id, Pin};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process, thread,
};

const MAIN: &str = "main";
const NODES: Id = 5_000;
/// Changes after the first commit, so that some objects are in the database.
const LATER: Id = 5;
/// The most entries that one chunk has.
const CHUNK: usize = 128;
/// How many leaves the engine reads at a time.
const AHEAD: usize = 32;

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-visit-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn body(id: Id, count: u64) -> Body {
    Body::new("Op", id, &[("count", Value::Uint(count))]).unwrap()
}
fn publish(file: &Path) -> (Repository, Pin) {
    let mut repo = Repository::create(file, Durability::System).unwrap();
    let mut store = Store::new();
    let mut edits: Vec<_> = (1..=NODES)
        .map(|id| Edit::PutNode(id, body(id, 0)))
        .collect();
    for id in 1..=NODES {
        let uses = (0..id % 4).map(|slot| EdgeDecl {
            id: id * 4 + slot,
            target: (id * 7 + slot) % NODES + 1,
            port: slot as u32,
            weight: 1.0,
            body: body(id, slot),
        });
        edits.push(Edit::SetRow(id, uses.collect()));
    }
    let first = commit(&store, &[], &edits).unwrap();
    repo.publish_packed(MAIN, &first, &[]).unwrap();
    let mut tip = first.admit(&mut store).unwrap();
    for n in 1..=LATER {
        let next = commit(&store, &[tip], &[Edit::PutNode(n * 900, body(n, n))]).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = next.admit(&mut store).unwrap();
    }
    (repo, tip)
}
/// What a visit meets until it ends, and how it ends.
fn met(g: &Graph<'_>, from: Id, to: Id) -> (Vec<String>, Result<(), Error>) {
    let mut out = vec![];
    let end = g.visit(from..=to, |step| {
        out.push(format!("{step:?}"));
        Ok(())
    });
    (out, end)
}
/// The same with one read for each.
fn single(g: &Graph<'_>) -> Vec<String> {
    let mut out = vec![];
    for id in 1..=NODES {
        out.push(format!("{:?}", Visited::Node(g.get(id).unwrap())));
        let row = g.row(id).unwrap();
        out.extend(
            row.uses()
                .iter()
                .map(|one| format!("{:?}", Visited::Use(*one))),
        );
    }
    out
}

#[test]
fn every_way_of_loading_meets_the_same_and_a_visit_keeps_nothing() {
    let dir = Scratch::new("same");
    let (repo, tip) = publish(&dir.file());
    let mut stores = [
        repo.load(Verify::Now).unwrap(),
        repo.load(Verify::OnRead).unwrap(),
        repo.load_mapped(fs::read).unwrap(),
        repo.load(Verify::OnRead).unwrap(),
    ];
    stores[3].hold_at_most(1);
    let expected = single(&Graph::open(&stores[0], tip).unwrap());
    for store in &stores {
        let g = Graph::open(store, tip).unwrap();
        // The commit and its state were read to open it.
        let before = store.in_memory();
        assert!(met(&g, 0, Id::MAX) == (expected.clone(), Ok(())));
        assert_eq!(store.in_memory(), before);
        let parts = [(0, 1_000), (1_001, 1_001), (1_002, 4_999), (5_000, Id::MAX)];
        let parts = thread::scope(|scope| {
            let g = &g;
            let all = parts.map(|(from, to)| scope.spawn(move || met(g, from, to)));
            all.map(|one| one.join().unwrap())
        });
        assert!(parts.iter().all(|(_, end)| end.is_ok()));
        assert!(parts.map(|(met, _)| met).concat() == expected);
        assert_eq!(store.in_memory(), before);
    }
    // One read for each keeps all of it.
    let store = repo.load(Verify::OnRead).unwrap();
    single(&Graph::open(&store, tip).unwrap());
    assert!(store.in_memory() > 100_000);
}
/// Several leaves are read at a time. If one is damaged, everything before it is met all the
/// same, and nothing after it.
#[test]
fn a_visit_ends_where_the_damage_is() {
    let dir = Scratch::new("damage");
    let (repo, tip) = publish(&dir.file());
    let expected = single(&Graph::open(&repo.load(Verify::Now).unwrap(), tip).unwrap());
    let pack = repo.packs().unwrap().remove(0);
    let whole = fs::read(&pack.path).unwrap();
    let bodies = 32 + 48 * pack.objects as usize;
    let (mut ended, mut untouched) = (0, 0);
    for at in (bodies..whole.len()).step_by((whole.len() - bodies) / 150) {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        fs::write(&pack.path, bytes).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let Ok(g) = Graph::open(&store, tip) else {
            continue;
        };
        let (found, end) = met(&g, 0, Id::MAX);
        assert!(expected.starts_with(&found));
        // Where a single read first says so.
        let is_bad = |id: &Id| [g.get(*id).err(), g.row(*id).err()].contains(&Some(Error::Damaged));
        let Some(bad) = (1..=NODES).find(is_bad) else {
            // In the maps that no visit reads, or between two objects.
            assert_eq!((found.len(), end), (expected.len(), Ok(())));
            untouched += 1;
            continue;
        };
        assert_eq!(end, Err(Error::Damaged));
        ended += 1;
        let before: usize = (1..bad).map(|id| 1 + (id % 4) as usize).sum();
        // The next use is read before the nodes in front of it are met.
        assert!(
            found.len() + 4 > before && found.len() <= before + 4 + CHUNK,
            "{bad}"
        );
    }
    assert!(ended > 50 && untouched > 10, "{ended} {untouched}");
    assert!(expected.len() > 2 * AHEAD * CHUNK);
}
/// A file that was cut off is no graph that ends early.
#[test]
fn a_visit_of_what_is_gone_is_an_error() {
    const CUTS: u64 = 20;
    let dir = Scratch::new("gone");
    let (repo, tip) = publish(&dir.file());
    let expected = single(&Graph::open(&repo.load(Verify::Now).unwrap(), tip).unwrap());
    let pack = repo.packs().unwrap().remove(0);
    let whole = fs::read(&pack.path).unwrap();
    let mut unread = 0;
    for cut in (1..CUTS).rev() {
        fs::write(&pack.path, &whole).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let g = Graph::open(&store, tip).unwrap();
        let file = fs::OpenOptions::new().write(true).open(&pack.path);
        file.unwrap().set_len(pack.length * cut / CUTS).unwrap();
        let (found, end) = met(&g, 0, Id::MAX);
        if end.is_ok() {
            // Only something that no visit reads was cut off.
            assert!(found == expected && unread == 0, "{cut}");
            continue;
        }
        assert_eq!(end, Err(Error::Unread), "{cut}");
        assert!(expected.starts_with(&found) && found.len() < expected.len());
        unread += 1;
    }
    assert!(unread > 5, "{unread}");
}
