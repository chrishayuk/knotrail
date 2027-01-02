#![cfg(feature = "dense")]
//! Repositories in which later commits are written as what differs from older chunks.
use knotrail::{ordered2::*, Error, Id, Pin};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process,
};

const MAIN: &str = "main";
const LIMIT: usize = 10_000;
const NODES: Id = 400;
/// Whether these are the first bytes of a segment with changes or lists of edits.
fn is_changed(bytes: &[u8]) -> bool {
    bytes.starts_with(b"KTSEG005") || bytes.starts_with(b"KTSEG006")
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-changes-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) % n
    }
}
fn node(id: Id, count: u64) -> Edit {
    let all = [("count", Value::Uint(count))];
    Edit::PutNode(id, Body::new("Span", id, &all).unwrap())
}
fn edge(id: Id, target: Id, weight: f64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new("Evidence", 1, &[]).unwrap(),
    }
}
/// The uses of the first graph have the numbers from 4 on.
fn first() -> Vec<Edit> {
    let row = |id: Id| {
        let uses = (0..4).map(|n| edge(id * 4 + n, (id * 7 + n) % NODES + 1, 1.0));
        Edit::SetRow(id, uses.collect())
    };
    (1..=NODES)
        .map(|id| node(id, 0))
        .chain((1..=NODES).map(row))
        .collect()
}
/// Some edits that fit together, all over the graph.
fn edits(r: &mut Random) -> Vec<Edit> {
    let mut all = BTreeMap::new();
    for _ in 0..1 + r.below(12) {
        let id = 4 + r.below(4 * NODES);
        let target = 1 + r.below(NODES);
        // Few weights, so that a chunk is now and then again what it was.
        all.insert(id, Edit::ReplaceEdge(edge(id, target, r.below(3) as f64)));
    }
    let mut all: Vec<Edit> = all.into_values().collect();
    if r.below(3) == 0 {
        all.push(node(1 + r.below(NODES), r.below(3)));
    }
    all
}
/// A dense repository with one commit.
fn begin(dir: &Dir) -> Repository {
    let mut repo = Repository::create(&dir.file(), Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &first()).unwrap();
    repo.publish(MAIN, &first, &[]).unwrap();
    compact(&mut repo);
    repo
}
fn compact(repo: &mut Repository) {
    let store = repo.load(Verify::OnRead).unwrap();
    repo.compact_dense(&store, &[], LIMIT).unwrap();
}
/// So many more commits. Gives every one with all that it declares, as a store that has
/// everything in memory and no repository says it.
fn go_on(repo: &mut Repository, r: &mut Random, count: usize) -> Vec<(Pin, String)> {
    go_on_as(repo, r, count, |_| false)
}
/// Some of them as if they were too large for the database.
fn go_on_as(
    repo: &mut Repository,
    r: &mut Random,
    count: usize,
    is_large: impl Fn(usize) -> bool,
) -> Vec<(Pin, String)> {
    let mut tip = repo.head(MAIN).unwrap().unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let mut alone = repo.load(Verify::Now).unwrap();
    let mut out = vec![];
    for n in 0..count {
        let edits = edits(r);
        let next = commit(&store, &[tip], &edits).unwrap();
        let same = commit(&alone, &[tip], &edits).unwrap();
        assert_eq!(next.pin(), same.pin());
        if is_large(n) {
            repo.publish_packed(MAIN, &next, &[]).unwrap();
        } else {
            repo.publish(MAIN, &next, &[]).unwrap();
        }
        tip = next.admit(&mut store).unwrap();
        same.admit(&mut alone).unwrap();
        out.push((tip, read(&alone, tip)));
    }
    out
}
/// Every declaration of a commit.
fn read(store: &Store<'_>, tip: Pin) -> String {
    let (mut out, g) = (String::new(), Graph::open(store, tip).unwrap());
    g.visit(0..=Id::MAX, |met| {
        out += &format!("{met:?}\n");
        Ok::<_, Error>(())
    })
    .unwrap();
    out
}
fn is_right(repo: &Repository, all: &[(Pin, String)]) {
    for verify in [Verify::Now, Verify::OnRead] {
        let store = repo.load(verify).unwrap();
        for (tip, expected) in all {
            assert!(read(&store, *tip) == *expected, "{verify:?}");
        }
        let tip = repo.head(MAIN).unwrap().unwrap();
        verify_history(&store, tip, LIMIT).unwrap();
        repo.check_heads(&store, LIMIT).unwrap();
    }
}
fn ask(file: &Path, sql: &str) -> i64 {
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}
const FEATURE: &str = "SELECT count(*) FROM knotrail_feature WHERE name='changes' AND need='read'";
/// Segments that hold changes, and the highest level of one.
fn changed(file: &Path) -> (i64, i64) {
    let from = "FROM knotrail_segment s JOIN knotrail_part p ON p.part=s.part
        WHERE CAST(substr(p.data,1,8) AS TEXT) IN ('KTSEG005','KTSEG006')";
    (
        ask(file, &format!("SELECT count(*) {from}")),
        ask(file, &format!("SELECT coalesce(max(s.level),-1) {from}")),
    )
}

/// Every commit reads as it was made, while segments are joined twice, and after every kind
/// of compaction. The names of all commits are those that a store without a repository gives.
#[test]
fn every_commit_reads_as_it_was_made() {
    let dir = Dir::new("history");
    let (mut repo, r) = (begin(&dir), &mut Random(5));
    assert_eq!(
        (changed(&dir.file()), changed_packs(&repo).len()),
        ((0, -1), 1)
    );
    let mut all = go_on(&mut repo, r, 300);
    assert_eq!(ask(&dir.file(), FEATURE), 1);
    let (segments, level) = changed(&dir.file());
    assert!(level >= 2 && segments < 48, "{segments} up to {level}");
    is_right(&repo, &all);
    compact(&mut repo);
    // Only the edits still rest on others.
    assert_eq!(changed(&dir.file()), (0, -1));
    assert_eq!(
        (ask(&dir.file(), FEATURE), changed_packs(&repo).len()),
        (1, 1)
    );
    is_right(&repo, &all);
    all.extend(go_on(&mut repo, r, 20));
    is_right(&repo, &all);
    // The way back to what every program reads.
    let store = repo.load(Verify::OnRead).unwrap();
    repo.compact(&store, &[], LIMIT).unwrap();
    assert_eq!(ask(&dir.file(), "SELECT count(*) FROM knotrail_feature"), 0);
    is_right(&repo, &all);
}
/// One use that changes again and again makes the longest chains.
#[test]
fn a_chain_ends_however_often_one_use_changes() {
    let dir = Dir::new("chain");
    let mut repo = begin(&dir);
    let mut tip = repo.head(MAIN).unwrap().unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let mut all = vec![];
    for n in 0..60 {
        let edit = Edit::ReplaceEdge(edge(40, 9, f64::from(n)));
        let next = commit(&store, &[tip], &[edit]).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = next.admit(&mut store).unwrap();
        all.push((tip, read(&store, tip)));
    }
    // Objects by how many others each needs.
    let mut depths = BTreeMap::<u8, usize>::new();
    let db = rusqlite::Connection::open(dir.file()).unwrap();
    let mut rows = db
        .prepare("SELECT part,length FROM knotrail_segment ORDER BY sequence")
        .unwrap();
    let rows = rows.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)));
    for row in rows.unwrap() {
        let (part, length) = row.unwrap();
        let mut bytes: Vec<u8> = vec![];
        for part in part..part + (length + 4031) / 4032 {
            let sql = "SELECT data FROM knotrail_part WHERE part=?1";
            bytes.extend::<Vec<u8>>(db.query_row(sql, [part], |r| r.get(0)).unwrap());
        }
        if is_changed(&bytes) {
            let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            for entry in bytes[16..].as_chunks::<37>().0.iter().take(count) {
                *depths.entry(entry[36] & 15).or_default() += 1;
            }
        }
    }
    assert_eq!(depths.keys().max(), Some(&8), "{depths:?}");
    is_right(&repo, &all);
}
/// An index goes with its changes, and comes back as it was, also after more commits.
#[test]
fn an_index_goes_with_its_changes() {
    for derived in [Derived::Incoming, Derived::Owners] {
        let dir = Dir::new(&format!("index-{derived:?}"));
        let (mut repo, r) = (begin(&dir), &mut Random(9));
        let all = go_on(&mut repo, r, 40);
        let dropped = repo.drop_index(derived).unwrap();
        assert!(!dropped.is_empty());
        for pack in dropped {
            fs::remove_file(pack.path).unwrap();
        }
        let store = repo.load(Verify::Now).unwrap();
        assert!(read(&store, all[39].0) == all[39].1);
        repo.build_index(derived, LIMIT).unwrap();
        is_right(&repo, &all);
        let more = go_on(&mut repo, r, 40);
        is_right(&repo, &more);
    }
}
#[test]
fn a_backup_has_all_of_it() {
    let dir = Dir::new("backup");
    let (mut repo, r) = (begin(&dir), &mut Random(3));
    let all = go_on(&mut repo, r, 50);
    let file = dir.0.join("copy");
    repo.backup(&file).unwrap();
    drop(repo);
    let mut copy = Repository::open(&file, Durability::System).unwrap();
    is_right(&copy, &all);
    let more = go_on(&mut copy, r, 20);
    is_right(&copy, &more);
}
/// The parts of all segments with changes: the number of each, and where the segment begins.
fn parts(file: &Path) -> Vec<(i64, usize)> {
    let db = rusqlite::Connection::open(file).unwrap();
    let sql =
        "SELECT s.part, s.length FROM knotrail_segment s JOIN knotrail_part p ON p.part=s.part
        WHERE CAST(substr(p.data,1,8) AS TEXT) IN ('KTSEG005','KTSEG006')";
    let mut stmt = db.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)));
    rows.unwrap()
        .map(Result::unwrap)
        .flat_map(|(part, len)| (0..(len + 4031) / 4032).map(move |n| (part + n, n as usize)))
        .collect()
}
/// What a repository with damage in it says: nothing that is wrong, and no silence.
/// Returns how many commits can still be read. `may_miss` if commits themselves are gone.
fn survives(repo: &Repository, all: &[(Pin, String)], may_miss: bool) -> usize {
    survives_in(&repo.load(Verify::OnRead).unwrap(), all, may_miss)
}
fn survives_in(store: &Store<'_>, all: &[(Pin, String)], may_miss: bool) -> usize {
    let mut whole = 0;
    for (tip, text) in all {
        let mut out = String::new();
        let read = Graph::open(store, *tip).and_then(|g| {
            g.visit(0..=Id::MAX, |met| {
                out += &format!("{met:?}\n");
                Ok::<_, Error>(())
            })
        });
        // Everything that was given is right, also before it was refused.
        assert!(text.starts_with(&out));
        match read {
            Ok(()) => {
                assert!(out == *text);
                whole += 1;
            }
            Err(Error::Damaged | Error::Invalid | Error::Incomplete) => {}
            Err(Error::Missing) if may_miss => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    whole
}
/// A byte that changed in a segment with changes, or in a pack with them, is noticed before
/// anything of it is used. What is lost is named, and what does not rest on it is read.
#[test]
fn damage_takes_what_rests_on_it_and_no_more() {
    let dir = Dir::new("damage");
    let (mut repo, r) = (begin(&dir), &mut Random(21));
    let all = go_on(&mut repo, r, 24);
    assert_eq!(repo.damaged_blocks().unwrap(), []);
    let db = rusqlite::Connection::open(dir.file()).unwrap();
    let (mut named, mut kept) = (0, 0);
    let places = parts(&dir.file());
    for round in 0..60 {
        let (part, _) = places[round % places.len()];
        let data: Vec<u8> = db
            .query_row(
                "SELECT data FROM knotrail_part WHERE part=?1",
                [part],
                |r| r.get(0),
            )
            .unwrap();
        let mut harmed = data.clone();
        harmed[r.below(data.len() as u64) as usize] ^= 1 << r.below(8);
        let set = "UPDATE knotrail_part SET data=?2 WHERE part=?1";
        db.execute(set, rusqlite::params![part, harmed]).unwrap();
        // All at once: refused.
        assert!(repo.load(Verify::Now).is_err());
        kept += survives(&repo, &all, false);
        match repo.damaged_blocks() {
            Ok(found) => {
                assert!(found.iter().all(|block| !block.objects.is_empty()));
                assert!(!found.is_empty());
                named += 1;
            }
            // Nothing says what a damaged directory had.
            Err(Failure::Graph(Error::Damaged | Error::Invalid)) => {}
            Err(e) => panic!("{e:?}"),
        }
        db.execute(set, rusqlite::params![part, data]).unwrap();
    }
    assert!(named > 10 && kept > 60, "{named} {kept}");
    assert_eq!(repo.damaged_blocks().unwrap(), []);
    is_right(&repo, &all);
    // The same in a pack.
    compact(&mut repo);
    let pack = repo.packs().unwrap();
    let pack = pack.iter().max_by_key(|pack| pack.length).unwrap();
    let whole = fs::read(&pack.path).unwrap();
    // The foot ends with the length and the magic, and the start comes before them, and
    // before the number of places and where they begin too if it has a table of them.
    let foot = if whole.ends_with(b"KTSEG007") { 40 } else { 24 };
    let start = whole.len() - foot;
    let start = u64::from_le_bytes(whole[start..start + 8].try_into().unwrap());
    kept = 0;
    let mut most = 0;
    for _ in 0..60 {
        let mut harmed = whole.clone();
        harmed[(8 + r.below(start - 8)) as usize] ^= 1 << r.below(8);
        fs::write(&pack.path, &harmed).unwrap();
        let found = repo.damaged_blocks().unwrap();
        most = most.max(found.iter().map(|block| block.objects.len()).sum());
        let now = survives(&repo, &all, false);
        assert!(!found.is_empty() || now == all.len());
        kept += now;
    }
    // Its first bytes say what it is.
    for at in 0..8 {
        let mut harmed = whole.clone();
        harmed[at] ^= 1;
        fs::write(&pack.path, &harmed).unwrap();
        assert!(repo.damaged_blocks().is_err());
        // Its end says it too, so whoever can still load all of it reads everything.
        if let Ok(store) = repo.load(Verify::Now) {
            assert_eq!(survives_in(&store, &all, false), all.len());
        }
        // Without that check it can be refused when it is first used, and is never wrong.
        if let Ok(store) = repo.load(Verify::OnRead) {
            survives_in(&store, &all, false);
        }
    }
    fs::write(&pack.path, &whole).unwrap();
    // A block has a few chunks, and at most 64 rest on each.
    assert!(kept > 60 && most > 1 && most < 20 * 65, "{kept} {most}");
    is_right(&repo, &all);
}
/// A segment that somebody took away, with what others rest on, is missing and not wrong.
#[test]
fn what_rests_on_something_that_is_gone_is_refused() {
    let dir = Dir::new("gone");
    let (mut repo, r) = (begin(&dir), &mut Random(4));
    let all = go_on(&mut repo, r, 10);
    for sequence in 1..=10 {
        let copy = repo
            .backup(&dir.0.join(format!("copy-{sequence}")))
            .unwrap();
        let file = dir.0.join(format!("copy-{sequence}"));
        let db = rusqlite::Connection::open(&file).unwrap();
        let sql = "DELETE FROM knotrail_segment WHERE sequence=?1";
        db.execute(sql, [sequence]).unwrap();
        let whole = survives(&copy, &all, true);
        assert!(whole < 10, "{sequence}: {whole}");
    }
    is_right(&repo, &all);
}
/// Packs that hold changes.
fn changed_packs(repo: &Repository) -> Vec<Pack> {
    let mut packs = repo.packs().unwrap();
    packs.retain(|pack| is_changed(&fs::read(&pack.path).unwrap()));
    packs
}
/// Large commits are changes in packs. They rest on small ones and small ones on them, and
/// all of it goes through everything that others go through.
#[test]
fn large_commits_are_changes_too() {
    let dir = Dir::new("large");
    let (mut repo, r) = (begin(&dir), &mut Random(77));
    let mut all = go_on_as(&mut repo, r, 60, |n| n % 3 == 0 || n > 45);
    assert!(changed_packs(&repo).len() > 25);
    assert_eq!(repo.damaged_blocks().unwrap(), []);
    is_right(&repo, &all);
    for derived in [Derived::Incoming, Derived::Owners] {
        for pack in repo.drop_index(derived).unwrap() {
            fs::remove_file(pack.path).unwrap();
        }
        is_right_bare(&repo, &all);
        repo.build_index(derived, LIMIT).unwrap();
        is_right(&repo, &all);
    }
    all.extend(go_on_as(&mut repo, r, 10, |n| n % 2 == 0));
    let copy = repo.backup(&dir.0.join("copy")).unwrap();
    is_right(&copy, &all);
    assert!(repo.unreferenced().unwrap().is_empty());
    compact(&mut repo);
    assert_eq!(changed_packs(&repo).len(), 1);
    is_right(&repo, &all);
}
fn is_right_bare(repo: &Repository, all: &[(Pin, String)]) {
    let store = repo.load(Verify::Now).unwrap();
    assert!(all.iter().all(|(tip, text)| read(&store, *tip) == *text));
}
/// A large commit takes fewer bytes as changes than as whole chunks.
#[test]
fn changes_make_a_large_commit_smaller() {
    let dir = Dir::new("smaller");
    let mut repo = begin(&dir);
    let tip = repo.head(MAIN).unwrap().unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let edits: Vec<_> = (1..=NODES).step_by(40).map(|id| node(id, 1)).collect();
    let next = commit(&store, &[tip], &edits).unwrap();
    let before: Vec<_> = repo.packs().unwrap().iter().map(|p| p.pin).collect();
    repo.publish_packed(MAIN, &next, &[]).unwrap();
    let mut new = repo.packs().unwrap();
    new.retain(|pack| !before.contains(&pack.pin));
    assert_eq!(new.len(), 2);
    let sum: u64 = new.iter().map(|pack| pack.length).sum();
    assert!(sum * 3 < next.segment().bytes().len() as u64, "{sum}");
    // A commit that is refused leaves no file.
    assert!(repo.publish_packed(MAIN, &next, &[]).is_err());
    assert!(repo.unreferenced().unwrap().is_empty());
    assert_eq!(repo.packs().unwrap().len(), before.len() + 2);
}
/// A byte that changed in a pack of changes is noticed and named, and no wrong thing is read.
#[test]
fn damage_to_a_large_commit_is_noticed() {
    let dir = Dir::new("large-damage");
    let (mut repo, r) = (begin(&dir), &mut Random(31));
    let all = go_on_as(&mut repo, r, 12, |n| n % 2 == 0);
    let (packs, mut kept) = (changed_packs(&repo), 0);
    for round in 0..40 {
        let pack = &packs[round % packs.len()];
        let whole = fs::read(&pack.path).unwrap();
        let mut harmed = whole.clone();
        harmed[(8 + r.below(whole.len() as u64 - 8)) as usize] ^= 1 << r.below(8);
        fs::write(&pack.path, &harmed).unwrap();
        assert!(repo.load(Verify::Now).is_err());
        match repo.damaged_blocks() {
            Ok(found) => assert!(found.iter().any(|block| block.pack == pack.pin)),
            Err(Failure::Graph(Error::Damaged | Error::Invalid)) => {}
            Err(e) => panic!("{e:?}"),
        }
        if let Ok(store) = repo.load(Verify::OnRead) {
            kept += survives_in(&store, &all, false);
        }
        fs::write(&pack.path, &whole).unwrap();
    }
    assert!(kept > 40, "{kept}");
    is_right(&repo, &all);
}
/// Two commits with the same edits have one list of them, and another graph each. The list
/// names the records of one of the two, which has to stay with it.
#[test]
fn two_branches_can_share_a_list_of_edits() {
    let dir = Dir::new("shared");
    let mut repo = begin(&dir);
    let root = repo.head(MAIN).unwrap().unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    repo.branch_at("other", root, &store).unwrap();
    // The other branch has one commit more before it, so its graph is another one.
    let apart = commit(&store, &[root], &[node(3, 9)]).unwrap();
    repo.publish("other", &apart, &[]).unwrap();
    let apart = apart.admit(&mut store).unwrap();
    let same: Vec<_> = (50..250).map(|id| node(id, 5)).collect();
    let mut all = vec![];
    for (branch, parent) in [(MAIN, root), ("other", apart)] {
        let next = commit(&store, &[parent], &same).unwrap();
        repo.publish(branch, &next, &[]).unwrap();
        let tip = next.admit(&mut store).unwrap();
        all.push((tip, read(&store, tip)));
    }
    assert_ne!(all[0], all[1]);
    for _ in 0..2 {
        is_right(&repo, &all);
        for (tip, _) in &all {
            verify_history(&repo.load(Verify::OnRead).unwrap(), *tip, LIMIT).unwrap();
        }
        assert_eq!(repo.damaged_blocks().unwrap(), []);
        compact(&mut repo);
    }
}

/// A compaction leaves a pack of lists, which rest on the graph. Damage to the graph is no
/// reason to keep an index.
#[test]
fn an_index_can_be_dropped_beside_a_damaged_graph() {
    let dir = Dir::new("beside");
    let mut repo = begin(&dir);
    for n in 1..=20 {
        let edits: Vec<_> = (1..=100).map(|i| node(i * 4 - n % 4, n)).collect();
        let store = repo.load(Verify::OnRead).unwrap();
        let tip = repo.head(MAIN).unwrap().unwrap();
        let next = commit(&store, &[tip], &edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
    }
    let store = repo.load(Verify::OnRead).unwrap();
    let packs = repo.compact_dense(&store, &[], LIMIT).unwrap();
    assert!(is_changed(&fs::read(&packs.last().unwrap().path).unwrap()));
    drop((store, repo));
    // The blocks of the graph come first in its pack.
    let mut bytes = fs::read(&packs[0].path).unwrap();
    bytes[1_000] ^= 16;
    fs::write(&packs[0].path, bytes).unwrap();
    let mut repo = Repository::open(&dir.file(), Durability::System).unwrap();
    let lost = repo.damaged_blocks().unwrap();
    let in_lists = |found: &DamagedBlock| found.pack == packs.last().unwrap().pin;
    assert!(lost.len() > 1 && lost.iter().any(in_lists), "{lost:?}");
    assert_eq!(repo.drop_index(Derived::Incoming).unwrap().len(), 1);
    // It is as lost as before, and that is still said.
    assert_eq!(repo.damaged_blocks().unwrap(), lost);
}
/// A large commit to a branch that has moved on is refused, and leaves nothing.
#[test]
fn a_large_commit_that_is_too_late_writes_nothing() {
    let dir = Dir::new("late");
    let mut repo = begin(&dir);
    let store = repo.load(Verify::OnRead).unwrap();
    let tip = repo.head(MAIN).unwrap().unwrap();
    let large: Vec<_> = (1..=200).map(|id| node(id, 7)).collect();
    let large = commit(&store, &[tip], &large).unwrap();
    let other = commit(&store, &[tip], &[node(1, 8)]).unwrap();
    repo.publish(MAIN, &other, &[]).unwrap();
    let before = fs::read_dir(&dir.0).unwrap().count();
    let late = repo.publish_packed(MAIN, &large, &[]);
    assert!(
        matches!(late, Err(Failure::Graph(Error::Stale))),
        "{late:?}"
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), before);
    assert_eq!(repo.head(MAIN).unwrap(), Some(other.pin()));
}
/// Two commits with the same edits on two graphs. The first is published and the second is a
/// trial that only the store has. Gives the repository, the store and both.
fn a_commit_and_its_trial(dir: &Dir, value: u64) -> (Repository, Store<'static>, [Pin; 2]) {
    let mut repo = begin(dir);
    let root = repo.head(MAIN).unwrap().unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let edits: Vec<_> = (50..250).map(|id| node(id, value)).collect();
    let apart = commit(&store, &[root], &[node(3, 9)]).unwrap();
    repo.publish(MAIN, &apart, &[]).unwrap();
    let apart = apart.admit(&mut store).unwrap();
    let next = commit(&store, &[apart], &edits).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    let next = next.admit(&mut store).unwrap();
    let trial = commit(&store, &[root], &edits).unwrap();
    let trial = trial.admit(&mut store).unwrap();
    (repo, store, [next, trial])
}
/// The pack of lists of a compaction has another name if the lists rest on another graph. So
/// one that fails leaves the pack that is in use as it is.
#[test]
fn a_compaction_that_fails_leaves_every_list() {
    // Which of the two commits comes first follows from their digests.
    for value in 5..13 {
        let dir = Dir::new(&format!("same-edits-{value}"));
        let (mut repo, store, [tip, trial]) = a_commit_and_its_trial(&dir, value);
        repo.compact_dense(&store, &[], LIMIT).unwrap();
        let before = repo.packs().unwrap();
        let bytes: Vec<_> = before.iter().map(|p| fs::read(&p.path).unwrap()).collect();
        let other = rusqlite::Connection::open(dir.file()).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(repo.compact_dense(&store, &[trial], LIMIT).is_err());
        other.execute_batch("ROLLBACK").unwrap();
        drop(repo);
        let mut repo = Repository::open(&dir.file(), Durability::System).unwrap();
        assert_eq!(repo.packs().unwrap(), before);
        for (pack, bytes) in before.iter().zip(bytes) {
            assert!(fs::read(&pack.path).unwrap() == bytes);
        }
        for verify in [Verify::Now, Verify::OnRead] {
            verify_history(&repo.load(verify).unwrap(), tip, LIMIT).unwrap();
        }
        assert_eq!(repo.damaged_blocks().unwrap(), []);
        compact(&mut repo);
    }
}
/// Somebody who opened the repository before a compaction still finds every list after it.
#[test]
fn a_reader_finds_its_lists_after_a_compaction() {
    for value in 5..13 {
        let dir = Dir::new(&format!("reader-{value}"));
        let (mut repo, store, [tip, trial]) = a_commit_and_its_trial(&dir, value);
        repo.compact_dense(&store, &[trial], LIMIT).unwrap();
        let reader = repo.load(Verify::OnRead).unwrap();
        Graph::open(&reader, tip).unwrap();
        repo.compact_dense(&store, &[], LIMIT).unwrap();
        verify_history(&reader, tip, LIMIT).unwrap();
        verify_history(&repo.load(Verify::Now).unwrap(), tip, LIMIT).unwrap();
    }
}
/// A commit that needs nothing of a repository does not ask for its packs.
#[test]
fn a_first_commit_needs_no_pack() {
    let dir = Dir::new("lost-pack");
    let mut repo = begin(&dir);
    fs::remove_file(repo.packs().unwrap().pop().unwrap().path).unwrap();
    // Enough of them that segments are joined.
    for n in 0..40 {
        let first = commit(&Store::new(), &[], &[node(1, n)]).unwrap();
        repo.publish(&format!("other-{n}"), &first, &[]).unwrap();
    }
}
/// A list can name records that its commit did not change. Damage to those stops neither the
/// commits elsewhere nor the joining of their segments, and is still noticed.
#[test]
fn damage_behind_a_list_stops_no_commit_elsewhere() {
    let dir = Dir::new("join-damage");
    let mut repo = begin(&dir);
    let store = repo.load(Verify::OnRead).unwrap();
    let tip = repo.head(MAIN).unwrap().unwrap();
    // These are declared again as they are.
    let mut edits: Vec<_> = (1..=40).map(|id| node(id, 0)).collect();
    edits.push(node(390, 1));
    let next = commit(&store, &[tip], &edits).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    let (mut went_on, mut lost_lists) = (0, 0);
    for n in 0..60 {
        let file = dir.0.join(format!("copy-{n}"));
        let copy = repo.backup(&file).unwrap();
        let pack = copy.packs().unwrap();
        let pack = pack.iter().max_by_key(|pack| pack.length).unwrap();
        let mut bytes = fs::read(&pack.path).unwrap();
        let at = 8 + n * (bytes.len() / 2) / 60;
        bytes[at] ^= 16;
        fs::write(&pack.path, bytes).unwrap();
        drop(copy);
        let mut copy = Repository::open(&file, Durability::System).unwrap();
        let mut is_whole = true;
        for i in 0..20 {
            let store = copy.load(Verify::OnRead).unwrap();
            let tip = copy.head(MAIN).unwrap().unwrap();
            // It may need the damaged chunk itself. What can be made can be published.
            let Ok(next) = commit(&store, &[tip], &[node(385 + i % 10, 5 + i)]) else {
                is_whole = false;
                break;
            };
            copy.publish(MAIN, &next, &[]).unwrap();
        }
        went_on += usize::from(is_whole);
        let store = copy.load(Verify::OnRead).unwrap();
        let tip = copy.head(MAIN).unwrap().unwrap();
        lost_lists += usize::from(verify_history(&store, tip, LIMIT).is_err());
    }
    assert!(went_on > 30 && lost_lists > 5, "{went_on} {lost_lists}");
}
