use super::*;
use crate::{
    ordered2::{
        commit, compact,
        schema::Map,
        segment::{self, open, Segment, Verify},
        Body, EdgeDecl, Edit, Failure, Store, Value,
    },
    pin, Error, Id, Pin,
};
use std::collections::BTreeMap;

const HISTORY: &[u8] = include_bytes!("../../../tests/data/ordered2-history.seg");

fn objects(segment: &[u8], id: Pin) -> Vec<(Pin, Vec<u8>)> {
    let mut entries = open(segment, id, Verify::Now).unwrap();
    entries.sort_unstable_by_key(|e| e.offset);
    let body = |e: &segment::Entry| (e.pin, e.body(segment).to_vec());
    entries.iter().map(body).collect()
}
fn pack(objects: &[(Pin, Vec<u8>)]) -> (Vec<u8>, Pin) {
    pack_in(objects, false)
}
/// The keys of the leaves of `N`, as a compaction gives them.
fn node_keys(objects: &[(Pin, Vec<u8>)]) -> Vec<u64> {
    objects
        .iter()
        .filter_map(|o| block::node_keys(&o.1))
        .flatten()
        .collect()
}
/// With a table of places if `is_placed` and the objects have leaves of `N`.
fn pack_in(objects: &[(Pin, Vec<u8>)], is_placed: bool) -> (Vec<u8>, Pin) {
    let mut out = vec![];
    let places = if is_placed {
        node_keys(objects)
    } else {
        vec![]
    };
    let mut writer = DenseWriter::placed(&mut out, super::table_of(places).unwrap()).unwrap();
    for (id, bytes) in objects {
        writer.put(*id, bytes).unwrap();
    }
    let (id, len) = writer.finish().unwrap();
    assert_eq!(len, out.len() as u64);
    (out, id)
}
/// All of it comes back, by itself and in order, and nothing else is found, with a table of
/// places and without. Returns the bytes of the pack without.
fn comes_back(objects: &[(Pin, Vec<u8>)]) -> usize {
    let placed = comes_back_in(objects, true);
    let plain = comes_back_in(objects, false);
    if node_keys(objects).is_empty() {
        assert_eq!(placed, plain);
    }
    plain
}
fn comes_back_in(objects: &[(Pin, Vec<u8>)], is_placed: bool) -> usize {
    let (bytes, id) = pack_in(objects, is_placed);
    let magic = match is_placed && !node_keys(objects).is_empty() {
        true => PLACED_MAGIC,
        false => MAGIC,
    };
    assert!(bytes.starts_with(magic) && bytes.ends_with(magic));
    let dense = Dense::open(&bytes[..], id).unwrap();
    assert_eq!(dense.len(), objects.len());
    let mut seen = BTreeMap::new();
    dense
        .each(|id, body| {
            seen.insert(id, body);
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, objects.iter().cloned().collect());
    for (id, body) in objects.iter().step_by(1 + objects.len() / 200) {
        assert_eq!(dense.read(id).unwrap().as_ref(), Some(body));
    }
    assert!(dense.read(&pin(b"never put")).unwrap().is_none());
    // The same objects in the same order are the same old segment.
    let expanded = dense.expand().unwrap();
    assert_eq!(expanded.pin(), Segment::seal(objects_in(&dense)).pin());
    for threads in [1, 2, 7] {
        dense.verify(threads).unwrap();
    }
    bytes.len()
}
fn objects_in(dense: &Dense<&[u8]>) -> Vec<(Pin, Vec<u8>)> {
    let mut all = vec![];
    let each = |id, bytes| {
        all.push((id, bytes));
        Ok(())
    };
    dense.each(each).unwrap();
    all
}
fn start(bytes: &[u8]) -> usize {
    let tail = &bytes[bytes.len() - bytes.len().min(reader::TAIL)..];
    let [_, _, start] = reader::measure(tail, bytes.len()).unwrap();
    start
}
struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    /// Some properties of every type, not the same for each record.
    fn body(&mut self, id: Id) -> Body {
        let text = "ab\u{e9}\0 ".repeat(self.below(4) as usize);
        let (number, few) = (self.below(u64::MAX), self.below(5));
        let all = [
            ("always", Value::Uint(few)),
            ("bytes", Value::Bytes(&text.as_bytes()[..text.len() / 2])),
            ("flag", Value::Bool(few == 1)),
            ("float", Value::Float(number as f64 / -3.0)),
            ("other", Value::Resource(pin(text.as_bytes()), number)),
            ("signed", Value::Int(number as i64)),
            ("small", Value::Int(few as i64 - 2)),
            ("text", Value::Text(&text)),
            ("zero", Value::Float(-0.0)),
        ];
        let mut some = all.to_vec();
        some.retain(|(name, _)| *name == "always" || self.below(3) > 0);
        let label = ["Op", "Span", "Evidence"][self.below(3) as usize];
        let origin = if few == 0 { 9 } else { id };
        Body::new(label, origin, &some).unwrap()
    }
    fn row(&mut self, ids: &[Id], owner: Id) -> Edit {
        let len = self.below(5);
        let row = (0..len).map(|slot| EdgeDecl {
            id: owner.wrapping_mul(8) + slot + 1,
            target: ids[self.below(ids.len() as u64) as usize],
            port: if self.below(9) == 0 { u32::MAX } else { 0 },
            weight: if self.below(9) == 0 { -0.5 } else { 1.0 },
            body: match self.below(4) {
                0 => self.body(owner),
                _ => Body::new("USES", owner, &[]).unwrap(),
            },
        });
        Edit::SetRow(owner, row.collect())
    }
}
/// Commits after each other, and the segment of them all.
fn history(seed: u64, size: u64, is_scattered: bool) -> Segment {
    let mut random = Random(seed);
    let ids: Vec<Id> = (1..=size)
        .map(|i| match is_scattered {
            true => (random.below(u64::MAX >> 4) << 1) | 1,
            false => i,
        })
        .collect();
    let mut store = Store::new();
    let mut edits: Vec<_> = ids
        .iter()
        .map(|id| Edit::PutNode(*id, random.body(*id)))
        .collect();
    edits.extend(ids.iter().map(|id| random.row(&ids, *id)));
    let mut tip = commit(&store, &[], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    for _ in 0..3 {
        let owner = ids[random.below(size) as usize];
        let edits = [
            Edit::PutNode(owner, random.body(owner)),
            random.row(&ids, owner),
        ];
        tip = commit(&store, &[tip], &edits)
            .unwrap()
            .admit(&mut store)
            .unwrap();
    }
    compact(&store, &[tip], 9).unwrap()
}

#[test]
fn every_object_of_a_history_comes_back() {
    let pinned: Pin =
        pin(&HISTORY[..32 + 48 * u64::from_le_bytes(HISTORY[8..16].try_into().unwrap()) as usize]);
    comes_back(&objects(HISTORY, pinned));
    comes_back(&[]);
    for seed in 1..40 {
        for is_scattered in [false, true] {
            let segment = history(seed, 1 + seed * seed / 2, is_scattered);
            comes_back(&objects(segment.bytes(), segment.pin()));
        }
    }
}
/// Two occurrences for each piece of evidence, with scattered identities, as a consumer of
/// this engine has them. The chunks of the two maps that say everything take a third.
#[test]
fn a_regular_graph_takes_a_third() {
    let mut random = Random(11);
    let mut ids: Vec<Id> = (0..3000)
        .map(|_| random.below(1 << 60) << 1 | 1 << 62)
        .collect();
    ids.sort_unstable();
    let mut rows = vec![(1, Body::new("Rule", 1, &[]).unwrap(), vec![])];
    for id in &ids {
        let edge = |owner: Id, slot, target, role| EdgeDecl {
            id: owner.wrapping_mul(4) + slot + 1,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(role, owner, &[]).unwrap(),
        };
        let role = ["Contributes", "FrequencyOnly"][usize::from(random.below(9) > 0)];
        let key = id.to_be_bytes();
        let span = Body::new("Span", *id, &[("key", Value::Bytes(&key[..5]))]).unwrap();
        rows.push((
            *id,
            span,
            vec![edge(*id, 0, id + 1, "Evidence"), edge(*id, 1, 1, role)],
        ));
        let counts = [
            ("checks", Value::Uint(random.below(9))),
            ("gain", Value::Float(random.below(1 << 50) as f64 / 7.0)),
            ("train", Value::Uint(4 + random.below(99))),
        ];
        let proof = Body::new("SpanEvidence", id + 1, &counts).unwrap();
        rows.push((id + 1, proof, vec![edge(id + 1, 0, 1, "MeasuredOn")]));
    }
    let load = crate::ordered2::load(&Store::new(), [7; 32], rows.into_iter().map(Ok)).unwrap();
    let mut all = objects(load.segment().bytes(), load.segment().pin());
    comes_back(&all);
    all.retain(|o| matches!(block::place(&o.1), Some((Map::Nodes | Map::Forward, _))));
    let before: usize = all.iter().map(|o| o.1.len() + segment::ENTRY).sum();
    let after = pack(&all).0.len();
    assert!(after * 3 < before, "{after} of {before}");
    // The identities of the occurrences are in the table once, and named by place.
    let placed = pack_in(&all, true).0.len();
    assert!(placed * 10 < after * 9, "{placed} of {after}");
}
/// What the columns cannot say is kept as it is.
#[test]
fn an_object_that_nobody_would_write_comes_back_too() {
    let segment = history(3, 200, false);
    let mut random = Random(77);
    let mut all = objects(segment.bytes(), segment.pin());
    for i in 0..all.len() {
        let mut body = all[i].1.clone();
        for _ in 0..1 + random.below(3) {
            let at = random.below(body.len() as u64) as usize;
            body[at] = body[at].wrapping_add(1 + random.below(255) as u8);
        }
        all.push((pin(&body), body));
    }
    all.push((pin(b""), vec![]));
    all.push((pin(b"KTR2T"), b"KTR2T".to_vec()));
    comes_back(&all);
}
/// A forger makes the directory anew. Then only the digests of the objects are left, and
/// they have to be enough. Nothing may panic or go on for long.
#[test]
fn changed_blocks_are_refused_and_never_give_another_object() {
    for is_placed in [false, true] {
        blocks_are_refused(is_placed);
    }
}
fn blocks_are_refused(is_placed: bool) {
    let segment = history(9, 60, true);
    let all = objects(segment.bytes(), segment.pin());
    let known: BTreeMap<_, _> = all.iter().cloned().collect();
    let (bytes, id) = pack_in(&all, is_placed);
    let start = start(&bytes);
    let mut random = Random(5);
    let (mut refused, mut same) = (0, 0);
    for at in (8..start).step_by(3) {
        let mut bad = bytes.clone();
        bad[at] ^= 1 << random.below(8);
        if random.below(4) == 0 {
            bad[at..start.min(at + 9)].fill(255);
        }
        // The directory does not cover the blocks, so the pin still fits.
        let dense = Dense::open(&bad[..], id).unwrap();
        let read = dense.each(|id, body| {
            assert_eq!(known[&id], body);
            Ok(())
        });
        assert_eq!(read.is_err(), dense.verify(3).is_err());
        // At most two neighbours are hit, and all else is still there.
        let damaged = dense.damaged().unwrap();
        assert_eq!(damaged.is_empty(), read.is_ok());
        assert!(damaged.len() <= 2);
        if at % 50 == 0 {
            let gone: Vec<_> = damaged.into_iter().flat_map(|(_, gone)| gone).collect();
            for (id, body) in &known {
                match dense.read(id) {
                    Ok(Some(found)) => assert!(found == *body && !gone.contains(id)),
                    Err(Failure::Graph(Error::Damaged)) => assert!(gone.contains(id)),
                    other => panic!("{other:?}"),
                }
            }
        }
        match read {
            Ok(()) => same += 1,
            Err(_) => refused += 1,
        }
    }
    assert!(refused > 100 * same, "{refused} {same}");
}
#[test]
fn a_changed_or_cut_directory_is_damaged() {
    for is_placed in [false, true] {
        directory_is_damaged(is_placed);
    }
}
fn directory_is_damaged(is_placed: bool) {
    let segment = history(2, 40, false);
    let (bytes, id) = pack_in(&objects(segment.bytes(), segment.pin()), is_placed);
    let start = start(&bytes);
    let refused = |bytes: &[u8], id| match Dense::open(bytes, id) {
        Err(Failure::Graph(e)) => Some(e),
        Err(e) => panic!("{e}"),
        Ok(_) => None,
    };
    for at in (start..bytes.len()).chain(0..8) {
        let mut bad = bytes.clone();
        bad[at] ^= 4;
        assert_eq!(refused(&bad, id), Some(Error::Damaged));
        // Made anew with a pin that fits, it is refused or says the same in another order.
        if at >= start {
            if let Ok(dense) = Dense::open(&bad[..], pin(&bad[start..])) {
                _ = dense.verify(2);
            }
        }
    }
    for len in (0..bytes.len()).step_by(7) {
        assert_eq!(refused(&bytes[..len], id), Some(Error::Damaged));
    }
    assert_eq!(refused(&bytes, pin(b"another")), Some(Error::Damaged));
}
/// Set to a directory with packs that another writer made in `python`. This reads them and
/// leaves packs of its own in `rust`, for scripts/check-dense.py.
const EXCHANGE: &str = "KNOTRAIL_DENSE";

#[test]
#[ignore = "needs packs of another writer, see scripts/check.sh"]
fn packs_of_another_writer_can_be_read() {
    let dir = std::path::PathBuf::from(std::env::var_os(EXCHANGE).unwrap());
    let mut count = 0;
    for file in std::fs::read_dir(dir.join("python")).unwrap() {
        let file = file.unwrap().path();
        let name = file.file_stem().unwrap().to_str().unwrap();
        let hex = name.rsplit_once('.').unwrap().1;
        let bytes: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let pack = std::fs::read(&file).unwrap();
        let dense = Dense::open(&pack[..], bytes.try_into().unwrap()).unwrap();
        dense.verify(2).unwrap_or_else(|e| panic!("{name}: {e}"));
        count += dense.len();
    }
    assert!(count > 1000, "{count}");
    std::fs::create_dir(dir.join("rust")).unwrap();
    for seed in 0..60 {
        let segment = history(seed + 50, 1 + seed * 20, seed.is_multiple_of(2));
        // Every third with a table of places.
        let is_placed = seed.is_multiple_of(3);
        let (bytes, id) = pack_in(&objects(segment.bytes(), segment.pin()), is_placed);
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(dir.join(format!("rust/{seed}.{hex}.pack")), bytes).unwrap();
    }
}
/// Takes about a minute on twelve cores.
#[test]
#[ignore = "long"]
fn ten_thousand_random_histories_come_back() {
    const HISTORIES: u64 = 10_000;
    let next = std::sync::atomic::AtomicU64::new(0);
    let work = || loop {
        let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if seed >= HISTORIES {
            return;
        }
        let size = 1 + Random(seed * 77 + 1).below(400);
        let segment = history(seed + 1000, size, seed.is_multiple_of(2));
        comes_back(&objects(segment.bytes(), segment.pin()));
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| (0..threads).for_each(|_| _ = scope.spawn(work)));
}
#[test]
fn an_object_is_not_taken_twice() {
    let mut writer = DenseWriter::new(vec![]).unwrap();
    writer.put(pin(b"one"), b"one").unwrap();
    writer.put(pin(b"one"), b"one").unwrap();
    assert!(writer.finish().is_err());
}
