#![cfg(feature = "dense")]
//! Repositories with packs in the experimental dense form.
#[path = "stored/seal.rs"]
mod seal;
use knotrail::{ordered2::*, pin, Error, Id, Pin};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process,
};

const MAIN: &str = "main";
const LIMIT: usize = 100;
const NODES: Id = 3_000;
const DENSE: &[u8] = b"KTSEG004";
/// The same with a table of places, which a compaction gives the pack of the graphs.
const PLACED: &[u8] = b"KTSEG007";
fn is_dense(bytes: &[u8]) -> bool {
    bytes.starts_with(DENSE) || bytes.starts_with(PLACED)
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-dense-{name}-{}", process::id()));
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
fn node(id: Id, count: u64) -> Edit {
    let key = pin(&id.to_le_bytes());
    let all = [
        ("count", Value::Uint(count)),
        ("key", Value::Bytes(&key[..5])),
    ];
    Edit::PutNode(id, Body::new("Span", id, &all).unwrap())
}
fn row(id: Id) -> Edit {
    let uses = (0..id % 4).map(|slot| EdgeDecl {
        id: id * 4 + slot,
        target: (id * 7 + slot) % NODES + 1,
        port: 0,
        weight: 1.0,
        body: Body::new(["Evidence", "Contributes"][slot as usize % 2], id, &[]).unwrap(),
    });
    Edit::SetRow(id, uses.collect())
}
/// Three commits on one branch, and the last of them.
fn begin(dir: &Dir) -> (Repository, Pin) {
    let mut repo = Repository::create(&dir.file(), Durability::System).unwrap();
    let mut store = Store::new();
    let first: Vec<_> = (1..=NODES)
        .map(|id| node(id, id % 9))
        .chain((1..=NODES).map(row))
        .collect();
    let mut tip = vec![];
    for edits in [first, vec![node(7, 70)], vec![node(1_500, 71)]] {
        let next = commit(&store, &tip, &edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = vec![next.admit(&mut store).unwrap()];
    }
    (repo, tip[0])
}
/// Every declaration of a commit, and that everything below it is right.
fn read(store: &Store<'_>, tip: Pin) -> String {
    verify_history(store, tip, LIMIT).unwrap();
    let mut out = String::new();
    let g = Graph::open(store, tip).unwrap();
    g.visit(0..=Id::MAX, |met| {
        out += &format!("{met:?}\n");
        Ok::<_, Error>(())
    })
    .unwrap();
    out
}
fn dense_pack(repo: &Repository) -> Pack {
    let mut packs = repo.packs().unwrap();
    packs.retain(|pack| is_dense(&fs::read(&pack.path).unwrap()));
    assert_eq!(packs.len(), 1);
    packs.remove(0)
}
/// The pack of the graphs comes first, then one for each index. The edits have one of their
/// own at the end, if there are any.
fn compact_dense(repo: &mut Repository) -> Vec<Pack> {
    let store = repo.load(Verify::OnRead).unwrap();
    let packs = repo.compact_dense(&store, &[], LIMIT).unwrap();
    let has_edits = |pack: &Pack| fs::read(&pack.path).unwrap().starts_with(b"KTSEG006");
    assert!(!packs[..3].iter().any(has_edits));
    assert!(packs[3..].len() <= 1 && packs[3..].iter().all(has_edits));
    packs
}
fn sum(packs: &[Pack]) -> (u64, u64) {
    let add = |sum: (u64, u64), p: &Pack| (sum.0 + p.length, sum.1 + p.objects);
    packs.iter().fold((0, 0), add)
}
fn has_feature(file: &Path) -> bool {
    has_named(file, "dense")
}
fn has_named(file: &Path, name: &str) -> bool {
    let db = rusqlite::Connection::open(file).unwrap();
    let sql = "SELECT count(*) FROM knotrail_feature WHERE name=?1 AND need='read'";
    db.query_row(sql, [name], |r| r.get::<_, i64>(0)).unwrap() == 1
}
/// The pack of the graphs names occurrences by place, and the repository says so to every
/// program, so that one which does not know it refuses the repository by that name.
#[test]
fn the_pack_of_the_graphs_has_a_table_of_places_and_says_so() {
    let dir = Dir::new("places");
    let (mut repo, tip) = begin(&dir);
    let expected = read(&repo.load(Verify::Now).unwrap(), tip);
    let packs = compact_dense(&mut repo);
    let first = fs::read(&packs[0].path).unwrap();
    assert!(first.starts_with(PLACED) && first.ends_with(PLACED));
    // Each index has a table of its own, so that it can go by itself.
    for index in &packs[1..3] {
        assert!(fs::read(&index.path).unwrap().starts_with(PLACED));
    }
    assert!(has_named(&dir.file(), "places"));
    assert!(read(&repo.load(Verify::Now).unwrap(), tip) == expected);
    drop(repo);
    // Without the row nobody would have been kept away, so the pack is refused, though
    // the repository is sealed as it is.
    seal::change(
        &dir.file(),
        "DELETE FROM knotrail_feature WHERE name='places'",
    );
    let opened = Repository::open(&dir.file(), Durability::System);
    let refused = opened.and_then(|repo| repo.load(Verify::OnRead).map(drop));
    assert!(
        matches!(refused, Err(Failure::Damaged(Damage::Repository))),
        "{refused:?}"
    );
    let back = "INSERT INTO knotrail_feature (name, version, need) VALUES ('places', 1, 'read')";
    seal::change(&dir.file(), back);
    assert!(
        read(
            &Repository::open(&dir.file(), Durability::System)
                .unwrap()
                .load(Verify::Now)
                .unwrap(),
            tip
        ) == expected
    );
    // A later version of the feature is refused by its name.
    seal::change(
        &dir.file(),
        "UPDATE knotrail_feature SET version = 2 WHERE name='places'",
    );
    match Repository::open(&dir.file(), Durability::System) {
        Err(Failure::Io(e)) => {
            let what = e.to_string();
            assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
            assert!(what.contains("feature places, version 2"), "{what}");
        }
        other => panic!("{:?}", other.map(drop)),
    }
    seal::change(
        &dir.file(),
        "UPDATE knotrail_feature SET version = 1 WHERE name='places'",
    );
    // The way back takes the row away.
    let mut repo = Repository::open(&dir.file(), Durability::System).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, &[], LIMIT).unwrap();
    assert!(!has_named(&dir.file(), "places"));
    assert!(read(&repo.load(Verify::Now).unwrap(), tip) == expected);
}

#[test]
fn everything_is_the_same_in_every_way_of_reading_it() {
    let dir = Dir::new("same");
    let (mut repo, tip) = begin(&dir);
    let expected = read(&repo.load(Verify::Now).unwrap(), tip);
    let usual = repo
        .compact(&repo.load(Verify::Now).unwrap(), &[], LIMIT)
        .unwrap();
    assert!(!has_feature(&dir.file()));
    let (length, objects) = sum(&compact_dense(&mut repo));
    assert!(has_feature(&dir.file()));
    assert_eq!(objects, usual.objects);
    assert!(length * 3 < usual.length * 2, "{length} {}", usual.length);
    for _ in 0..2 {
        let stores = [
            repo.load(Verify::Now).unwrap(),
            repo.load(Verify::OnRead).unwrap(),
            repo.load_mapped(fs::read).unwrap(),
        ];
        for store in &stores {
            assert!(read(store, tip) == expected);
        }
        let looked = Repository::look(&dir.file(), |repo| {
            Ok(read(&repo.load(Verify::OnRead)?, tip))
        });
        assert!(looked.unwrap() == expected);
        repo = Repository::open(&dir.file(), Durability::System).unwrap();
    }
    // The way back gives the file that there was before, bit for bit.
    let bytes = fs::read(&usual.path).unwrap();
    fs::remove_file(&usual.path).unwrap();
    let again = repo
        .compact(&repo.load(Verify::OnRead).unwrap(), &[], LIMIT)
        .unwrap();
    assert_eq!(again, usual);
    assert!(fs::read(&again.path).unwrap() == bytes);
    assert!(!has_feature(&dir.file()));
}
#[test]
fn later_commits_and_a_backup_stand_on_it() {
    let dir = Dir::new("later");
    let (mut repo, mut tip) = begin(&dir);
    compact_dense(&mut repo);
    for n in 0..40 {
        let mut store = repo.load(Verify::OnRead).unwrap();
        let next = commit(
            &store,
            &[tip],
            &[node(n * 31 + 1, 100 + n), row(n * 17 + 2)],
        )
        .unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tip = next.admit(&mut store).unwrap();
    }
    let expected = read(&repo.load(Verify::Now).unwrap(), tip);
    assert_eq!(
        verify_history(&repo.load(Verify::OnRead).unwrap(), tip, LIMIT),
        Ok(43)
    );
    let copy = repo.backup(&dir.0.join("copy")).unwrap();
    assert!(has_feature(&dir.0.join("copy")));
    assert!(read(&copy.load(Verify::OnRead).unwrap(), tip) == expected);
    // Once more, with what was written since.
    let old: Vec<_> = repo.packs().unwrap().into_iter().map(|p| p.path).collect();
    let new = compact_dense(&mut repo);
    let left = repo.unreferenced().unwrap();
    // An index that did not change is the same file.
    assert!(!left.is_empty() && left.iter().all(|path| old.contains(path)));
    assert!(read(&repo.load(Verify::OnRead).unwrap(), tip) == expected);
    assert!(new.iter().all(|pack| repo.packs().unwrap().contains(pack)));
}
/// Damage is noticed before anything of it is used, it is named, and it takes one block. A
/// backup has everything under the same identities.
#[test]
fn damage_is_named_and_stays_where_it_is() {
    let dir = Dir::new("damage");
    let (mut repo, tip) = begin(&dir);
    let packs = compact_dense(&mut repo);
    let (pack, edit_pack) = (&packs[0], &packs[3]);
    let expected = read(&repo.load(Verify::Now).unwrap(), tip);
    let backup = repo.backup(&dir.0.join("backup")).unwrap();
    assert_eq!(repo.damaged_blocks().unwrap(), []);
    let whole = fs::read(&pack.path).unwrap();
    // The foot ends with the length and the magic, and the table has two more numbers.
    let start = whole.len() - if whole.ends_with(PLACED) { 40 } else { 24 };
    let start = u64::from_le_bytes(whole[start..start + 8].try_into().unwrap()) as usize;
    let (mut lost, mut most, mut lists) = (0, 0, 0);
    for at in (8..start).step_by(start / 60) {
        let mut bytes = whole.clone();
        bytes[at] ^= 16;
        fs::write(&pack.path, &bytes).unwrap();
        let repo = Repository::open(&dir.file(), Durability::System).unwrap();
        let damaged = repo.damaged_blocks().unwrap();
        // Edits that name something of it are lost with it, and named too.
        let Some((block, others)) = damaged.split_first() else {
            assert!(read(&repo.load(Verify::Now).unwrap(), tip) == expected);
            continue;
        };
        lost += 1;
        most = most.max(block.objects.len());
        assert_eq!(block.pack, pack.pin);
        // So are changes in the same pack that rest on it.
        let packs = [pack.pin, edit_pack.pin];
        assert!(others.iter().all(|other| packs.contains(&other.pack)));
        lists += usize::from(others.iter().any(|other| other.pack == edit_pack.pin));
        assert!(!block.objects.is_empty());
        assert!(matches!(
            repo.load(Verify::Now),
            Err(Failure::Graph(Error::Damaged))
        ));
        // Each occurrence is right or refused, and nearly all are right.
        let store = repo.load(Verify::OnRead).unwrap();
        let good = backup.load(Verify::OnRead).unwrap();
        let Ok(g) = Graph::open(&store, tip) else {
            continue;
        };
        let same = Graph::open(&good, tip).unwrap();
        let mut refused = 0;
        for id in (1..=NODES).step_by(7) {
            match (g.get(id), g.row(id)) {
                (Ok(found), Ok(row)) => {
                    assert!(found == same.get(id).unwrap() && row == same.row(id).unwrap());
                }
                (Err(Error::Damaged), _) | (_, Err(Error::Damaged)) => refused += 1,
                other => panic!("{other:?}"),
            }
        }
        let is_inner = refused as Id > NODES / 14;
        assert!(!is_inner || block.objects.len() < 30, "{refused}");
    }
    assert!(
        lost > 40 && most <= 128 && lists > 10,
        "{lost} {most} {lists}"
    );
    // In the directory it takes everything, and is never taken for something absent.
    for at in (start..whole.len()).step_by(997) {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        fs::write(&pack.path, &bytes).unwrap();
        let repo = Repository::open(&dir.file(), Durability::System).unwrap();
        assert!(repo.damaged_blocks().is_err());
        assert!(repo.load(Verify::Now).is_err());
        let store = repo.load(Verify::OnRead);
        let absent = store.and_then(|store| Ok(Graph::open(&store, pin(b"nothing")).map(drop)?));
        assert!(
            !matches!(absent, Err(Failure::Graph(Error::Missing))),
            "{at}"
        );
    }
    for len in [0, 7, 8, 47, 48, start, whole.len() - 1] {
        fs::write(&pack.path, &whole[..len]).unwrap();
        // Opening it notices that already.
        let opened = Repository::open(&dir.file(), Durability::System);
        assert!(opened.and_then(|repo| repo.load(Verify::OnRead)).is_err());
    }
    let backup = Repository::open(&dir.0.join("backup"), Durability::System).unwrap();
    let store = backup.load(Verify::Now).unwrap();
    assert_eq!(backup.head(MAIN).unwrap(), Some(tip));
    assert!(read(&store, tip) == expected);
}
/// What a writer lists is what it was given, whatever the names are.
#[test]
fn every_commit_keeps_its_name() {
    let dir = Dir::new("names");
    let (mut repo, tip) = begin(&dir);
    let names = |repo: &Repository| -> BTreeSet<(String, Pin)> {
        repo.branches().unwrap().into_iter().collect()
    };
    repo.branch("other", MAIN).unwrap();
    let before = names(&repo);
    compact_dense(&mut repo);
    assert_eq!(names(&repo), before);
    let store = repo.load(Verify::OnRead).unwrap();
    assert_eq!(
        repo.check_heads(&store, LIMIT).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(repo.head("other").unwrap(), Some(tip));
}
/// More threads than a store has ways to read, while the packs below them change their form
/// and old ones go.
#[test]
fn threads_read_the_same_while_packs_come_and_go() {
    const THREADS: u64 = 12;
    let dir = Dir::new("threads");
    let (mut repo, tip) = begin(&dir);
    compact_dense(&mut repo);
    let mut store = repo.load(Verify::OnRead).unwrap();
    store.hold_at_most(1);
    let whole = repo.load(Verify::Now).unwrap();
    let (g, same) = (
        Graph::open(&store, tip).unwrap(),
        Graph::open(&whole, tip).unwrap(),
    );
    let expected = read(&whole, tip);
    std::thread::scope(|scope| {
        for t in 0..THREADS {
            let (store, whole, expected) = (&store, &whole, &expected);
            scope.spawn(move || {
                for n in 0..300 {
                    let id = (t * 7919 + n * 104_729) % NODES + 1;
                    assert!(g.get(id).unwrap() == same.get(id).unwrap());
                    assert!(g.row(id).unwrap() == same.row(id).unwrap());
                }
                assert!(read(store, tip) == *expected && read(whole, tip) == *expected);
            });
        }
        for is_dense in [false, true, false, true] {
            let all = repo.load(Verify::Now).unwrap();
            match is_dense {
                true => repo.compact_dense(&all, &[], LIMIT).unwrap(),
                false => vec![repo.compact(&all, &[], LIMIT).unwrap()],
            };
            for old in repo.unreferenced().unwrap() {
                // Windows keeps a file that somebody reads.
                let removed = fs::remove_file(old);
                assert!(removed.is_ok() || cfg!(windows));
            }
        }
    });
}
fn declared(id: Id) -> Result<Declared, Error> {
    let (Edit::PutNode(_, body), Edit::SetRow(_, uses)) = (node(id, id % 9), row(id)) else {
        unreachable!()
    };
    Ok((id, body, uses))
}
/// Nothing beside the database that no row names.
fn is_tidy(repo: &Repository) -> bool {
    repo.unreferenced().unwrap().is_empty()
}
#[test]
fn an_import_is_what_a_load_of_the_same_rows_gives() {
    let dir = Dir::new("import");
    let mut repo = Repository::create(&dir.file(), Durability::System).unwrap();
    let source = pin(b"source");
    let empty = Store::new();
    let loaded = load(&empty, source, (1..=NODES).map(declared)).unwrap();
    repo.sort_within(0);
    let tip = repo
        .import_dense(MAIN, source, (1..=NODES).map(declared), &[])
        .unwrap();
    assert_eq!(tip, loaded.pin());
    assert_eq!(repo.head(MAIN).unwrap(), Some(tip));
    assert!(has_feature(&dir.file()) && is_tidy(&repo));
    let direct = dense_pack(&repo);
    assert!(repo.damaged_blocks().unwrap().is_empty());
    let mut usual = Store::new();
    loaded.admit(&mut usual).unwrap();
    let expected = read(&usual, tip);
    let store = repo.load(Verify::OnRead).unwrap();
    assert!(read(&store, tip) == expected);
    audit(&store, tip).unwrap();
    assert_eq!(repo.without().unwrap(), Derived::ALL);
    for derived in Derived::ALL {
        repo.build_index(derived, LIMIT).unwrap();
    }
    let built = sum(&repo.packs().unwrap());
    // Both ways make packs of the same objects and of nearly the same size.
    let compacted = compact_dense(&mut repo);
    assert_eq!(compacted[0].objects, direct.objects);
    assert_eq!(sum(&compacted).1, built.1);
    assert!(built.0 * 100 < sum(&compacted).0 * 103);
    let store = repo.load(Verify::OnRead).unwrap();
    // The graph can be changed and read as always.
    let next = commit(&store, &[tip], &[node(9, 90)]).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    verify_history(&store, next.pin(), LIMIT).unwrap();
    // Piece by piece it is the same commit, and the same pack.
    let one_by_one = (1..=NODES).flat_map(|id| {
        let (id, body, uses) = declared(id).unwrap();
        let uses = uses.into_iter().map(Piece::Use);
        std::iter::once(Piece::Node(id, body)).chain(uses).map(Ok)
    });
    let other = Dir::new("pieces");
    let mut pieces = Repository::create(&other.file(), Durability::System).unwrap();
    pieces.sort_within(0);
    let made = pieces.import_dense_pieces(MAIN, source, one_by_one, &[], &[]);
    assert_eq!(made.unwrap(), tip);
    assert_eq!(dense_pack(&pieces).pin, direct.pin);
    // The smallest graph there is.
    let none = repo.import_dense("none", source, [], &[]).unwrap();
    assert_eq!(none, load(&empty, source, []).unwrap().pin());
    audit(&repo.load(Verify::Now).unwrap(), none).unwrap();
}
#[test]
fn an_import_that_fails_leaves_nothing() {
    let dir = Dir::new("refused");
    let mut repo = Repository::create(&dir.file(), Durability::System).unwrap();
    let source = pin(b"source");
    let last = NODES;
    let missing = |id| match id {
        // Its target does not exist.
        LAST => {
            let (id, body, mut uses) = declared(id)?;
            uses.push(EdgeDecl {
                id: 1,
                target: NODES + 1,
                port: 0,
                weight: 1.0,
                body: body.clone(),
            });
            Ok((id, body, uses))
        }
        _ => declared(id),
    };
    const LAST: Id = NODES;
    let refused = repo.import_dense(MAIN, source, (1..=last).map(missing), &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Invalid))));
    let twice = [declared(1), declared(1)];
    let refused = repo.import_dense(MAIN, source, twice, &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Invalid))));
    let (_, _, mut uses) = (1..=last)
        .map(|id| declared(id).unwrap())
        .find(|d| !d.2.is_empty())
        .unwrap();
    let no_owner = [Ok(Piece::Use(uses.remove(0)))];
    let refused = repo.import_dense_pieces(MAIN, source, no_owner, &[], &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Invalid))));
    let (id, body, _) = declared(1).unwrap();
    let cut = [Ok(Piece::Node(id, body)), Err(Error::Unsupported)];
    let refused = repo.import_dense_pieces(MAIN, source, cut, &[], &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Unsupported))));
    let stopped = (1..=last).map(|id| match id {
        LAST => Err(Error::Unsupported),
        _ => declared(id),
    });
    let refused = repo.import_dense(MAIN, source, stopped, &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Unsupported))));
    assert!(is_tidy(&repo) && repo.packs().unwrap().is_empty());
    assert!(!has_feature(&dir.file()) && repo.branches().unwrap().is_empty());
    // A name that is taken is refused before a row is asked for.
    repo.import_dense(MAIN, source, (1..=9).map(small), &[])
        .unwrap();
    let asked = std::iter::from_fn(|| -> Option<Result<Declared, Error>> { panic!("asked") });
    let refused = repo.import_dense(MAIN, source, asked, &[]);
    assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
    assert!(is_tidy(&repo));
}
fn small(id: Id) -> Result<Declared, Error> {
    declared(id).map(|(id, body, _)| (id, body, vec![]))
}
#[test]
fn a_large_commit_is_dense_where_others_are() {
    let dir = Dir::new("packed");
    let (mut repo, tip) = begin(&dir);
    compact_dense(&mut repo);
    let store = repo.load(Verify::OnRead).unwrap();
    let edits: Vec<_> = (1..=NODES).map(|id| node(id, id % 9 + 100)).collect();
    let next = commit(&store, &[tip], &edits).unwrap();
    repo.publish_packed(MAIN, &next, &[]).unwrap();
    let packs = repo.packs().unwrap();
    // What changed is in a pack of its own, if that takes less.
    assert!([5, 6].contains(&packs.len()));
    let is_dense = |pack: &&Pack| is_dense(&fs::read(&pack.path).unwrap());
    assert_eq!(packs.iter().filter(is_dense).count(), 4);
    let mut whole = repo.load(Verify::Now).unwrap();
    let expected = read(&whole, next.pin());
    whole.hold_at_most(1);
    let seen = repo.load(Verify::OnRead).unwrap();
    assert!(read(&seen, next.pin()) == expected);
    // Where none is dense yet, a program without the feature can still read everything.
    let other = Dir::new("packed-usual");
    let (mut repo, tip) = begin(&other);
    let store = repo.load(Verify::Now).unwrap();
    let next = commit(&store, &[tip], &edits).unwrap();
    repo.publish_packed(MAIN, &next, &[]).unwrap();
    assert!(!has_feature(&other.file()));
}
/// What the indexes say: consumers of every occurrence, and where each use is.
fn indexed(store: &Store<'_>, tip: Pin) -> String {
    let g = Graph::open(store, tip).unwrap();
    let mut out = String::new();
    for id in 1..=NODES {
        out += &format!("{:?}\n", g.incoming(id).unwrap());
        for used in g.row(id).unwrap().uses() {
            out += &format!("{:?}\n", g.edge(used.id).unwrap());
        }
    }
    out
}
/// Every commit with changes of uses, on two branches: from the last of [`begin`] on.
fn go_on(repo: &mut Repository, tip: Pin) -> Vec<Pin> {
    let mut store = repo.load(Verify::Now).unwrap();
    let mut tips = vec![tip];
    let another = |id: Id, target| {
        let Edit::SetRow(_, mut uses) = row(id) else {
            unreachable!()
        };
        uses[0].target = target;
        Edit::SetRow(id, uses)
    };
    for edits in [
        vec![another(5, 9)],
        vec![Edit::SetRow(7, vec![]), another(11, 7)],
        vec![another(6, 10), Edit::RemoveEdge(1_001 * 4)],
    ] {
        let next = commit(&store, &[tips[tips.len() - 1]], &edits).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        tips.push(next.admit(&mut store).unwrap());
    }
    repo.branch_at("other", tips[1], &store).unwrap();
    let next = commit(&store, &[tips[1]], &[another(9, 1)]).unwrap();
    repo.publish("other", &next, &[]).unwrap();
    tips.push(next.pin());
    tips
}
#[test]
fn an_index_goes_and_comes_back_the_same() {
    let dir = Dir::new("derived");
    let (mut repo, tip) = begin(&dir);
    let tips = go_on(&mut repo, tip);
    let before: Vec<_> = compact_dense(&mut repo);
    let whole = repo.load(Verify::Now).unwrap();
    let expected: Vec<_> = tips.iter().map(|t| read(&whole, *t)).collect();
    let said: Vec<_> = tips.iter().map(|t| indexed(&whole, *t)).collect();
    for gone in [&Derived::ALL[..], &Derived::ALL[..1], &Derived::ALL[1..]] {
        for derived in gone {
            assert_eq!(repo.drop_index(*derived).unwrap().len(), 1);
        }
        assert_eq!(repo.without().unwrap(), gone);
        for path in repo.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
        }
        let has = |derived| !gone.contains(&derived);
        let mapped = repo.load_mapped(fs::read).unwrap();
        let backup = dir.0.join(format!("backup-{gone:?}"));
        let backup = repo.backup(&backup).unwrap();
        for store in [
            repo.load(Verify::Now).unwrap(),
            repo.load(Verify::OnRead).unwrap(),
            mapped,
            backup.load(Verify::OnRead).unwrap(),
        ] {
            let g = Graph::open(&store, tip).unwrap();
            let same = Graph::open(&whole, tip).unwrap();
            assert_eq!(g.nodes(), same.nodes());
            for t in &tips {
                assert_eq!(audit(&store, *t), audit(&whole, *t));
                verify_history(&store, *t, LIMIT).unwrap();
            }
            // It is said that an index is missing, and never that something is not there.
            match has(Derived::Incoming) {
                true => assert_eq!(g.incoming(3), same.incoming(3)),
                false => assert_eq!(g.incoming(3), Err(Error::Unindexed)),
            }
            match has(Derived::Owners) {
                true => assert_eq!(g.edge(5 * 4), same.edge(5 * 4)),
                false => assert_eq!(g.edge(5 * 4), Err(Error::Unindexed)),
            }
            let edit = [Edit::SetRow(5, vec![])];
            let refused = commit(&store, &[tip], &edit);
            assert!(matches!(refused, Err(Error::Unindexed)), "{gone:?}");
            // Occurrences alone need no index, and the commit is the same.
            let edit = [node(11, 5)];
            let [new, old] = [&store, &whole].map(|s| commit(s, &[tip], &edit).unwrap().pin());
            assert_eq!(new, old);
            // A program that knows no index to be left out could not read this.
            let refused = repo.compact(&store, &[], LIMIT);
            assert!(matches!(refused, Err(Failure::Graph(Error::Unindexed))));
        }
        for derived in gone {
            repo.build_index(*derived, LIMIT).unwrap();
        }
        assert_eq!(repo.without().unwrap(), []);
        for (n, t) in tips.iter().enumerate() {
            let store = repo.load(Verify::OnRead).unwrap();
            assert!(read(&store, *t) == expected[n] && indexed(&store, *t) == said[n]);
        }
        // The same packs again, whatever was built in which order.
        let after = compact_dense(&mut repo);
        assert_eq!(after, before);
    }
}
#[test]
fn damage_to_an_index_costs_only_the_index() {
    let dir = Dir::new("index-damage");
    let (mut repo, tip) = begin(&dir);
    let packs = compact_dense(&mut repo);
    let whole = repo.load(Verify::Now).unwrap();
    let (expected, said) = (read(&whole, tip), indexed(&whole, tip));
    let mut bytes = fs::read(&packs[1].path).unwrap();
    bytes[100] ^= 1;
    fs::write(&packs[1].path, &bytes).unwrap();
    assert_eq!(repo.damaged_blocks().unwrap().len(), 1);
    assert!(repo.load(Verify::Now).is_err());
    let dropped = repo.drop_index(Derived::Incoming).unwrap();
    assert_eq!(dropped, packs[1..2]);
    fs::remove_file(&packs[1].path).unwrap();
    repo.build_index(Derived::Incoming, LIMIT).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert!(read(&store, tip) == expected && indexed(&store, tip) == said);
    // An index of another graph is not taken for the right one.
    assert!(repo
        .build_index(Derived::Incoming, LIMIT)
        .unwrap()
        .is_empty());
}
/// Commits go on while an index is left out, and those are indexed as well.
#[test]
fn later_commits_are_indexed_too() {
    let dir = Dir::new("later-index");
    let (mut repo, tip) = begin(&dir);
    compact_dense(&mut repo);
    repo.drop_index(Derived::Incoming).unwrap();
    repo.drop_index(Derived::Owners).unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let put = commit(&store, &[tip], &[node(1, 77), node(NODES + 1, 1)]).unwrap();
    repo.publish(MAIN, &put, &[]).unwrap();
    // It stays left out in a compaction. The other pack has the edits.
    let store = repo.load(Verify::OnRead).unwrap();
    assert_eq!(repo.compact_dense(&store, &[], LIMIT).unwrap().len(), 2);
    assert_eq!(repo.without().unwrap(), Derived::ALL);
    for derived in Derived::ALL {
        repo.build_index(derived, LIMIT).unwrap();
    }
    let mut store = repo.load(Verify::OnRead).unwrap();
    let next = commit(&store, &[put.pin()], &[row(1), Edit::RemoveEdge(5 * 4)]).unwrap();
    repo.publish(MAIN, &next, &[]).unwrap();
    let last = next.admit(&mut store).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(verify_history(&store, last, LIMIT).unwrap(), 5);
    indexed(&store, last);
    let usual = repo.compact(&store, &[], LIMIT).unwrap();
    assert!(!is_dense(&fs::read(usual.path).unwrap()));
    assert!(!has_feature(&dir.file()));
}

/// More uses than the least limit holds are sorted in a file, and nothing tells afterwards.
#[test]
fn an_import_and_its_indexes_are_the_same_if_a_file_sorts_them() {
    const MANY: u64 = 9_000;
    let rows = || {
        (1..=MANY).map(|id| {
            let uses = (0..3).map(|slot| EdgeDecl {
                id: (id * 3 + slot).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                target: 1 + (id * 7 + slot * 1_001) % MANY,
                port: 0,
                weight: 1.0,
                body: Body::new("uses", 1, &[]).unwrap(),
            });
            Ok((id, Body::new("Op", id, &[]).unwrap(), uses.collect()))
        })
    };
    let dir = Dir::new("sorted");
    let mut packs = vec![];
    for (n, limit) in [0, usize::MAX].into_iter().enumerate() {
        let file = dir.0.join(format!("graph-{n}"));
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        repo.sort_within(limit);
        let tip = repo
            .import_dense(MAIN, pin(b"source"), rows(), &[])
            .unwrap();
        for derived in Derived::ALL {
            assert_eq!(repo.build_index(derived, LIMIT).unwrap().len(), 1);
        }
        assert!(is_tidy(&repo));
        let store = repo.load(Verify::Now).unwrap();
        audit(&store, tip).unwrap();
        packs.push(
            repo.packs()
                .unwrap()
                .iter()
                .map(|p| p.pin)
                .collect::<Vec<_>>(),
        );
        // What is wrong leaves nothing behind.
        let twice = rows().chain(rows().take(1));
        assert!(repo
            .import_dense("other", pin(b"source"), twice, &[])
            .is_err());
        assert!(is_tidy(&repo));
    }
    assert_eq!(packs[0], packs[1]);
}

/// Written along with the graph, an index is the pack that `build_index` would write.
#[test]
fn an_import_can_write_its_indexes_at_once() {
    let source = pin(b"source");
    let pieces = || {
        (1..=NODES).flat_map(|id| {
            let (id, body, uses) = declared(id).unwrap();
            let uses = uses.into_iter().map(Piece::Use);
            std::iter::once(Piece::Node(id, body)).chain(uses).map(Ok)
        })
    };
    let pins = |repo: &Repository| {
        let mut pins: Vec<Pin> = repo.packs().unwrap().iter().map(|p| p.pin).collect();
        pins.sort_unstable();
        pins
    };
    let [incoming, owners] = Derived::ALL;
    for (n, with) in [vec![], vec![incoming], vec![owners], vec![owners, incoming]]
        .into_iter()
        .enumerate()
    {
        let (one, two) = (Dir::new("at-once"), Dir::new("after"));
        let mut repo = Repository::create(&one.file(), Durability::System).unwrap();
        // With a file and without.
        repo.sort_within(if n % 2 == 0 { 0 } else { 64 << 20 });
        let tip = repo.import_dense_pieces(MAIN, source, pieces(), &with, &[]);
        let tip = tip.unwrap();
        let mut after = Repository::create(&two.file(), Durability::System).unwrap();
        let rows = (1..=NODES).map(declared);
        assert_eq!(after.import_dense(MAIN, source, rows, &[]).unwrap(), tip);
        for derived in &with {
            after.build_index(*derived, LIMIT).unwrap();
        }
        assert_eq!(pins(&repo), pins(&after));
        assert_eq!(repo.without().unwrap(), after.without().unwrap());
        assert_eq!(repo.without().unwrap().len(), 2 - with.len());
        assert!(is_tidy(&repo) && repo.damaged_blocks().unwrap().is_empty());
        if with.len() < 2 {
            continue;
        }
        // It can be edited at once, and an index can go and come back.
        let store = repo.load(Verify::Now).unwrap();
        audit(&store, tip).unwrap();
        let next = commit(&store, &[tip], &[Edit::SetRow(9, vec![])]).unwrap();
        repo.publish(MAIN, &next, &[]).unwrap();
        for derived in Derived::ALL {
            assert!(!repo.drop_index(derived).unwrap().is_empty());
            repo.build_index(derived, LIMIT).unwrap();
        }
        let store = repo.load(Verify::Now).unwrap();
        verify_history(&store, next.pin(), LIMIT).unwrap();
    }
}
/// The second index can find a mistake after the first has its file.
#[test]
fn an_import_with_indexes_that_fails_leaves_nothing() {
    let dir = Dir::new("indexes-refused");
    let mut repo = Repository::create(&dir.file(), Durability::System).unwrap();
    let source = pin(b"source");
    let edge = |id, target| {
        Piece::Use(EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: declared(1).unwrap().1,
        })
    };
    let start = |id| Piece::Node(id, declared(id).unwrap().1);
    for within in [0, 64 << 20] {
        repo.sort_within(within);
        // An identity that two uses have, and a target that is not there.
        for (second, target) in [(7, 1), (8, 3)] {
            let wrong = [start(1), edge(7, 2), start(2), edge(second, target)];
            let wrong = wrong.map(Ok);
            let refused = repo.import_dense_pieces(MAIN, source, wrong, &Derived::ALL, &[]);
            assert!(matches!(refused, Err(Failure::Graph(Error::Invalid))));
            assert!(is_tidy(&repo) && repo.packs().unwrap().is_empty());
            assert!(!has_feature(&dir.file()) && repo.branches().unwrap().is_empty());
        }
    }
    // An index that older graphs here lack stays out.
    let small = || [start(1), edge(7, 2), start(2)].map(Ok);
    repo.import_dense_pieces("none", source, small(), &[Derived::Owners], &[])
        .unwrap();
    assert_eq!(repo.without().unwrap(), [Derived::Incoming]);
    repo.import_dense_pieces(MAIN, pin(b"other"), small(), &Derived::ALL, &[])
        .unwrap();
    assert_eq!(repo.without().unwrap(), [Derived::Incoming]);
    assert!(is_tidy(&repo));
    repo.build_index(Derived::Incoming, LIMIT).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    for (_, tip) in repo.branches().unwrap() {
        audit(&store, tip).unwrap();
    }
}
