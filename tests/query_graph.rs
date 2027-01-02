#![cfg(feature = "query")]
//! A query on a graph gives what a plain search over the same rows gives: the
//! same results in the same order, for the same number of visits. The plain
//! search is written here and shares nothing with the one in the library.
#[path = "random/xorshift.rs"]
mod random;

use knotrail::{
    cypher::parse, ordered2::*, Answer, Error, Filter, Found, Id, Limits, Output, Pin, Query,
    Unanswered,
};
use random::Random;
use std::collections::{BTreeMap, BTreeSet};

/// Queries that need more visits than this only have to be refused by both.
const MOST: usize = 2_000;
/// Rows with more uses than this are read once in a query.
const KEPT: usize = 16;
/// No limit on reads.
fn visits(visits: usize) -> Limits {
    let reads = usize::MAX;
    Limits { visits, reads }
}
fn over_visits<T>() -> Result<T, Unanswered> {
    Err(Error::Limit.into())
}
const LABELS: [&str; 2] = ["Pump", "Tank"];
const ROLES: [&str; 2] = ["FEEDS", "SPARE"];

impl Random {
    fn next(&mut self, n: usize) -> usize {
        (self.draw() % n as u64) as usize
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.next(from.len())]
    }
}
#[derive(Clone, Copy, Debug)]
struct Wire {
    edge: Id,
    target: Id,
    role: &'static str,
}
impl Wire {
    fn declare(&self) -> EdgeDecl {
        EdgeDecl {
            id: self.edge,
            target: self.target,
            port: 0,
            weight: 1.0,
            body: Body::new(self.role, 1, &[]).unwrap(),
        }
    }
}
/// The label and the row of every occurrence.
type Plain = BTreeMap<Id, (&'static str, Vec<Wire>)>;

fn body(id: Id, label: &str) -> Body {
    Body::new(label, id, &[("value", Value::Int(-(id as i64)))]).unwrap()
}
/// What a plain search finds: the end of every matching path, in the order of
/// owners and slots, and the starts and uses that it looked at.
struct Expected {
    visits: usize,
    ends: Vec<Id>,
}
fn accepts(filter: &Filter, id: Id, label: &str) -> bool {
    let is_labelled = filter.label.as_deref().is_none_or(|only| only == label);
    is_labelled && filter.id.is_none_or(|only| only == id)
}
/// Depth first over the rows as they are written down, with no index. A use is
/// taken at most once on a path, and every use that is looked at costs a visit,
/// whatever its role.
struct Search<'a> {
    query: &'a Query,
    plain: &'a Plain,
    left: usize,
    /// Owner and slot of each use on the path.
    path: Vec<(Id, usize)>,
    ends: Vec<Id>,
}
impl Search<'_> {
    /// None once the visits are used up.
    fn debit(&mut self) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        Some(())
    }
    fn follow(&mut self, id: Id) -> Option<()> {
        let plain = self.plain;
        if self.query.reverse {
            for (owner, (_, row)) in plain {
                for (slot, wire) in row.iter().enumerate() {
                    if wire.target == id {
                        self.consider(wire, (*owner, slot), *owner)?;
                    }
                }
            }
        } else {
            for (slot, wire) in plain[&id].1.iter().enumerate() {
                self.consider(wire, (id, slot), wire.target)?;
            }
        }
        Some(())
    }
    fn consider(&mut self, wire: &Wire, taken: (Id, usize), end: Id) -> Option<()> {
        self.debit()?;
        if wire.role != self.query.role.as_str() || self.path.contains(&taken) {
            return Some(());
        }
        self.path.push(taken);
        let is_long_enough = self.path.len() >= self.query.min as usize;
        if is_long_enough && accepts(&self.query.to, end, self.plain[&end].0) {
            self.ends.push(end);
        }
        if self.path.len() < self.query.max as usize {
            self.follow(end)?;
        }
        self.path.pop();
        Some(())
    }
}
/// None if it needs more visits than these.
fn search(plain: &Plain, query: &Query, most: usize) -> Option<Expected> {
    let mut search = Search {
        query,
        plain,
        left: most,
        path: vec![],
        ends: vec![],
    };
    let starts: Vec<Id> = match query.from.id {
        Some(id) => vec![id],
        None => plain.keys().copied().collect(),
    };
    for id in starts {
        search.debit()?;
        let is_start = plain
            .get(&id)
            .is_some_and(|(label, _)| accepts(&query.from, id, label));
        if is_start {
            search.follow(id)?;
        }
    }
    Some(Expected {
        visits: most - search.left,
        ends: search.ends,
    })
}
/// One graph as rows written down and as commits.
struct Both {
    plain: Plain,
    store: Store<'static>,
    tip: Pin,
    last_edge: Id,
}
impl Both {
    /// Edge IDs count up in owner and slot order.
    fn import(mut plain: Plain) -> Self {
        let mut last_edge = 0;
        for wire in plain.values_mut().flat_map(|(_, row)| row) {
            last_edge += 1;
            wire.edge = last_edge;
        }
        let puts = plain
            .iter()
            .map(|(id, (label, _))| Edit::PutNode(*id, body(*id, label)));
        let rows = plain
            .iter()
            .map(|(id, (_, row))| Edit::SetRow(*id, row.iter().map(Wire::declare).collect()));
        let edits: Vec<Edit> = puts.chain(rows).collect();
        let mut store = Store::new();
        let first = commit(&store, &[], &edits).unwrap();
        let tip = first.admit(&mut store).unwrap();
        Self {
            plain,
            store,
            tip,
            last_edge,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    fn wire(&mut self, r: &mut Random) -> Wire {
        self.last_edge += 1;
        let ids: Vec<Id> = self.plain.keys().copied().collect();
        Wire {
            edge: self.last_edge,
            target: r.pick(&ids),
            role: r.pick(&ROLES),
        }
    }
    /// Insert, remove, retarget or move uses, or change occurrences.
    fn edit(&mut self, r: &mut Random) {
        let ids: Vec<Id> = self.plain.keys().copied().collect();
        let owner = r.pick(&ids);
        let new = self.wire(r);
        let row = &mut self.plain.get_mut(&owner).unwrap().1;
        let slot = r.next(row.len() + 1);
        let edit = match r.next(7) {
            0 if slot < row.len() => Edit::RemoveEdge(row.remove(slot).edge),
            1 if slot < row.len() => {
                row[slot].target = new.target;
                Edit::ReplaceEdge(row[slot].declare())
            }
            2 => {
                row.reverse();
                Edit::SetRow(owner, row.iter().map(Wire::declare).collect())
            }
            3 if !row.is_empty() => {
                let by = slot % row.len();
                row.rotate_left(by);
                Edit::SetRow(owner, row.iter().map(Wire::declare).collect())
            }
            4 => {
                let (id, label) = (1 + r.next(200) as Id, r.pick(&LABELS));
                self.plain.entry(id).or_default().0 = label;
                Edit::PutNode(id, body(id, label))
            }
            _ => {
                row.insert(slot, new);
                Edit::InsertEdge(owner, slot, new.declare())
            }
        };
        self.publish(edit);
    }
    fn publish(&mut self, edit: Edit) {
        let next = commit(&self.store, &[self.tip], &[edit]).unwrap();
        self.tip = next.admit(&mut self.store).unwrap();
    }
    /// Turn a row round, so that its IDs run against its slots.
    fn turn(&mut self, owner: Id) {
        let row = &mut self.plain.get_mut(&owner).unwrap().1;
        row.reverse();
        let row = row.iter().map(Wire::declare).collect();
        self.publish(Edit::SetRow(owner, row));
    }
    /// Owners that have two uses of one target whose IDs run against the slots.
    fn against_the_slots(&self) -> usize {
        let is_against = |row: &Vec<Wire>| {
            let mut last = BTreeMap::new();
            row.iter()
                .any(|w| last.insert(w.target, w.edge).is_some_and(|e| e > w.edge))
        };
        self.plain.values().filter(|(_, r)| is_against(r)).count()
    }
}
fn random_graph(r: &mut Random, nodes: usize) -> Plain {
    let ids: BTreeSet<Id> = (0..nodes).map(|_| 1 + r.next(200) as Id).collect();
    let ids: Vec<Id> = ids.into_iter().collect();
    // Few targets in some graphs, so that owners repeat them.
    let targets = &ids[..1 + r.next(ids.len())];
    let most = r.pick(&[2, 4, 7]);
    let wire = |r: &mut Random| Wire {
        edge: 0,
        target: r.pick(targets),
        role: r.pick(&ROLES),
    };
    ids.iter()
        .map(|id| {
            let row = (0..r.next(most)).map(|_| wire(r)).collect();
            (*id, (r.pick(&LABELS), row))
        })
        .collect()
}
fn is_same(found: &Found<'_>, ends: &[Id], plain: &Plain) -> bool {
    match found {
        Found::Ids(ids) => ids == ends,
        Found::Count(count) => *count == ends.len(),
        Found::Nodes(nodes) => {
            let nodes = nodes.iter().map(|node| {
                let record = node.record;
                (node.id, record.label, record.origin, record.get("value"))
            });
            nodes.eq(ends.iter().map(|id| {
                let value = Some(Value::Int(-(*id as i64)));
                (*id, plain[id].0, *id, value)
            }))
        }
    }
}
/// What was compared, so that a test can tell that it compared something.
#[derive(Debug, Default)]
struct Seen {
    answers: usize,
    results: usize,
    refusals: usize,
}
impl Seen {
    fn compare(&mut self, query: &Query, graph: &Graph<'_>, plain: &Plain) {
        let Some(expected) = search(plain, query, MOST) else {
            assert_eq!(query.run(graph, visits(MOST)), over_visits(), "{query:?}");
            self.refusals += 1;
            return;
        };
        let answer = query.run(graph, visits(expected.visits)).unwrap();
        assert_eq!(answer.commit, graph.commit());
        assert_eq!(answer.visits, expected.visits, "{query:?}");
        let nodes = plain.len();
        let uses: usize = plain.values().map(|(_, row)| row.len()).sum();
        if query.reverse {
            assert!(answer.reads <= KEPT * answer.visits + uses, "{query:?}");
        } else {
            let starts = query.from.id.map_or(nodes, |_| 1);
            assert_eq!(answer.reads, answer.visits - starts, "{query:?}");
        }
        let same = is_same(&answer.found, &expected.ends, plain);
        assert!(same, "{query:?}\n{answer:?}\n{:?}", expected.ends);
        assert_eq!(query.run(graph, visits(MOST)).as_ref(), Ok(&answer));
        if let Some(short) = expected.visits.checked_sub(1) {
            assert_eq!(query.run(graph, visits(short)), over_visits(), "{query:?}");
        }
        let mut limits = Limits {
            visits: expected.visits,
            reads: answer.reads,
        };
        assert_eq!(query.run(graph, limits).as_ref(), Ok(&answer));
        if let Some(short) = answer.reads.checked_sub(1) {
            limits.reads = short;
            let refused = Err(Unanswered::Reads(short));
            assert_eq!(query.run(graph, limits), refused, "{query:?}");
        }
        if let Found::Nodes(nodes) = &answer.found {
            for node in nodes {
                assert_eq!(*node, graph.get(node.id).unwrap());
            }
        }
        self.answers += 1;
        self.results += match answer.found {
            Found::Nodes(nodes) => nodes.len(),
            Found::Ids(ids) => ids.len(),
            Found::Count(count) => count,
        };
    }
    /// Every direction and output with these hops and random ends.
    fn ask(&mut self, both: &Both, r: &mut Random, hops: impl Iterator<Item = (u8, u8)>) {
        let graph = both.graph();
        let ids: Vec<Id> = both.plain.keys().copied().collect();
        let end = |r: &mut Random, ids: &[Id]| Filter {
            label: (r.next(3) == 0).then(|| r.pick(&LABELS).into()),
            // Sometimes an ID that is not there.
            id: match r.next(5) {
                0 => Some(1 + r.next(210) as Id),
                1 | 2 => Some(r.pick(ids)),
                _ => None,
            },
        };
        for (min, max) in hops {
            for reverse in [false, true] {
                for output in [Output::Node, Output::Id, Output::Count] {
                    let mut to = end(r, &ids);
                    if r.next(2) == 0 {
                        to.id = None;
                    }
                    let query = Query {
                        from: end(r, &ids),
                        to,
                        reverse,
                        role: r.pick(&["FEEDS", "FEEDS", "SPARE", "OTHER"]).into(),
                        min,
                        max,
                        output,
                    };
                    self.compare(&query, &graph, &both.plain);
                }
            }
        }
    }
}
fn all_lengths(most: u8) -> impl Iterator<Item = (u8, u8)> {
    (1..=most).flat_map(move |min| (min..=most).map(move |max| (min, max)))
}
#[test]
fn random_graphs_answer_like_a_plain_search() {
    let (mut seen, mut against) = (Seen::default(), 0);
    for seed in 1..=150 {
        let r = &mut Random(seed * 7919);
        let nodes = 1 + r.next(30);
        let mut both = Both::import(random_graph(r, nodes));
        seen.ask(&both, r, all_lengths(5));
        for _ in 0..4 {
            (0..8).for_each(|_| both.edit(r));
            seen.ask(&both, r, all_lengths(3));
        }
        against += both.against_the_slots();
    }
    println!("{seen:?}, {against} owners with IDs against the slots");
    assert!(seen.answers > 15_000 && seen.results > 100_000);
    assert!(seen.refusals > 10 && against > 100);
}
/// Lines, cycles and pairs that few enough paths go through for 16 hops.
#[test]
fn every_length_answers_like_a_plain_search() {
    let mut seen = Seen::default();
    for (nodes, twice) in [(1, 1), (1, 2), (3, 1), (2, 2), (20, 1)] {
        let row = |id: Id| {
            let wire = Wire {
                edge: 0,
                target: id % nodes + 1,
                role: ROLES[0],
            };
            let is_double = id == 1 && twice == 2;
            vec![wire; if is_double { 2 } else { 1 }]
        };
        let plain = (1..=nodes).map(|id| (id, (LABELS[0], row(id)))).collect();
        let both = Both::import(plain);
        for seed in 1..=3 {
            seen.ask(&both, &mut Random(seed), all_lengths(16));
        }
    }
    println!("{seen:?}");
    assert!(seen.answers > 10_000 && seen.results > 10_000);
}
/// Rows on both sides of the length from which they are kept, with repeated
/// targets, and one target with many readers.
#[test]
fn wide_rows_answer_like_a_plain_search() {
    let mut seen = Seen::default();
    for (seed, width) in (1..).zip([15, 16, 17, 40, 300]) {
        let r = &mut Random(seed);
        let mut plain = Plain::new();
        for id in 1..=60 {
            let len = if id <= 3 { width } else { 1 };
            let wire = |r: &mut Random| Wire {
                edge: 0,
                target: if id <= 3 { 1 + r.next(20) as Id } else { 1 },
                role: r.pick(&ROLES),
            };
            let row = (0..len).map(|_| wire(r)).collect();
            plain.insert(id, (r.pick(&LABELS), row));
        }
        let mut both = Both::import(plain);
        for owner in 1..=3 {
            for _ in 0..20 {
                seen.ask(&both, r, all_lengths(2));
            }
            (0..30).for_each(|_| both.edit(r));
            both.turn(owner);
            assert!(both.against_the_slots() > 0);
        }
    }
    println!("{seen:?}");
    assert!(seen.answers > 2_000 && seen.results > 100_000);
}
/// Pump 1 uses tank 2 twice, and the IDs of the uses run against the slots.
fn small() -> (Store<'static>, Pin) {
    let wire = |edge, target, role| Wire { edge, target, role }.declare();
    let edits = [
        Edit::PutNode(1, body(1, "Pump")),
        Edit::PutNode(2, body(2, "Tank")),
        Edit::PutNode(3, body(3, "Pump")),
        Edit::SetRow(
            1,
            vec![
                wire(30, 2, "FEEDS"),
                wire(20, 3, "SPARE"),
                wire(10, 2, "FEEDS"),
            ],
        ),
        Edit::SetRow(2, vec![wire(5, 1, "FEEDS")]),
        Edit::SetRow(3, vec![wire(40, 2, "FEEDS")]),
    ];
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let tip = first.admit(&mut store).unwrap();
    (store, tip)
}
/// The expected answers are written down by hand.
#[test]
fn a_small_graph_answers_as_worked_out_by_hand() {
    let (store, tip) = small();
    let graph = Graph::open(&store, tip).unwrap();
    for (text, cost, reads, ids) in [
        (
            "MATCH (a {id:1})-[:FEEDS]->(b) RETURN b.id",
            4,
            3,
            &[2, 2][..],
        ),
        (
            "MATCH (a {id:1})-[:FEEDS*1..2]->(b) RETURN b.id",
            6,
            5,
            &[2, 1, 2, 1],
        ),
        // The third hop can only take the use that the first one left.
        (
            "MATCH (a {id:1})-[:FEEDS*3..3]->(b) RETURN b.id",
            12,
            11,
            &[2, 2],
        ),
        (
            "MATCH (a {id:2})<-[:FEEDS]-(b) RETURN b.id",
            4,
            4,
            &[1, 1, 3],
        ),
        ("MATCH (a {id:3})<-[:FEEDS]-(b) RETURN b.id", 2, 3, &[]),
        ("MATCH (a {id:3})<-[:SPARE]-(b) RETURN b.id", 2, 3, &[1]),
        ("MATCH (a:Pump)-[:FEEDS]->(b) RETURN b.id", 7, 4, &[2, 2, 2]),
        ("MATCH (a {id:9})-[:FEEDS]->(b) RETURN b.id", 1, 0, &[]),
        ("MATCH (a:Tank {id:1})-[:FEEDS]->(b) RETURN b.id", 1, 0, &[]),
    ] {
        let query = parse(text).unwrap();
        let expected = Answer {
            commit: tip,
            visits: cost,
            reads,
            found: Found::Ids(ids.to_vec()),
        };
        assert_eq!(query.run(&graph, visits(cost)), Ok(expected), "{text}");
        assert_eq!(query.run(&graph, visits(cost - 1)), over_visits(), "{text}");
    }
}
/// The counts are written down, so that they are the same on every platform. One
/// owner has a long row, and ten others read what it reads.
#[test]
fn visits_and_reads_are_these_counts() {
    const LONG: Id = 1_000;
    const FIRST: Id = 100;
    let wire = |target| Wire {
        edge: 0,
        target,
        role: ROLES[0],
    };
    let mut plain: Plain = (FIRST..FIRST + LONG)
        .map(|id| (id, (LABELS[1], vec![])))
        .collect();
    plain.insert(1, (LABELS[0], (FIRST..FIRST + LONG).map(wire).collect()));
    for id in 2..=11 {
        let row = [FIRST, FIRST + 1, FIRST, FIRST + id].map(wire);
        plain.insert(id, (LABELS[0], row.to_vec()));
    }
    let both = Both::import(plain);
    let graph = both.graph();
    for (text, cost, reads, paths) in [
        // A start and one use, for which the whole row is read.
        ("(a {id:900})<-[:FEEDS]-(b)", 2, 1_000, 1),
        ("(a {id:101})<-[:FEEDS]-(b)", 12, 1_040, 11),
        ("(a {id:100})<-[:FEEDS]-(b)", 22, 1_040, 21),
        ("(a {id:1})-[:FEEDS]->(b)", 1_001, 1_000, 1_000),
        ("(a {id:2})-[:FEEDS]->(b)", 5, 4, 4),
        // The long row once, and each of the short ones for three targets.
        ("(a:Tank)<-[:FEEDS]-(b)", 2_051, 1_120, 1_040),
        ("(a)-[:FEEDS]->(b)", 2_051, 1_040, 1_040),
    ] {
        let query = parse(&format!("MATCH {text} RETURN count(b)")).unwrap();
        let limits = Limits {
            visits: cost,
            reads,
        };
        let expected = Answer {
            commit: both.tip,
            visits: cost,
            reads,
            found: Found::Count(paths),
        };
        assert_eq!(query.run(&graph, limits), Ok(expected), "{text}");
        let fewer_visits = Limits {
            visits: cost - 1,
            ..limits
        };
        assert_eq!(query.run(&graph, fewer_visits), over_visits(), "{text}");
        for reads in [0, reads / 2, reads - 1] {
            let fewer = Limits { reads, ..limits };
            assert_eq!(query.run(&graph, fewer), Err(Unanswered::Reads(reads)));
        }
    }
}
#[test]
fn plans_out_of_bounds_are_refused() {
    let (store, tip) = small();
    let graph = Graph::open(&store, tip).unwrap();
    let query = parse("MATCH (a)-[:FEEDS]->(b) RETURN b").unwrap();
    for (min, max) in [(0, 1), (2, 1), (1, 17)] {
        let query = Query {
            min,
            max,
            ..query.clone()
        };
        assert_eq!(query.run(&graph, visits(MOST)), over_visits());
    }
}
/// Damage anywhere either changes nothing or refuses the whole answer, also when
/// a part of it was found already.
#[test]
fn a_damaged_chunk_gives_no_partial_answer() {
    const NODES: Id = 600;
    let row = |id: Id| {
        let wire = |target| Wire {
            edge: 0,
            target,
            role: ROLES[0],
        };
        vec![wire(id % NODES + 1), wire(1 + id * 7 % NODES)]
    };
    let plain = (1..=NODES).map(|id| (id, (LABELS[0], row(id)))).collect();
    let both = Both::import(plain);
    let segment = compact(&both.store, &[both.tip], 1).unwrap();
    let whole = |arrow: &str| parse(&format!("MATCH (a){arrow}(b) RETURN b")).unwrap();
    let first = |arrow: &str| parse(&format!("MATCH (a {{id:1}}){arrow}(b) RETURN b")).unwrap();
    for arrow in ["-[:FEEDS]->", "<-[:FEEDS]-"] {
        let queries = [whole(arrow), first(arrow)];
        let graph = both.graph();
        let expected = queries
            .each_ref()
            .map(|q| q.run(&graph, visits(MOST)).unwrap());
        assert_eq!(expected[0].visits as Id, 3 * NODES);
        let mut in_the_middle = 0;
        for at in (0..segment.bytes().len()).step_by(97) {
            let mut bad = segment.bytes().to_vec();
            bad[at] ^= 1;
            let mut store = Store::new();
            if store.mount(bad).is_err() {
                continue;
            }
            let Ok(graph) = Graph::open(&store, both.tip) else {
                continue;
            };
            let answers = queries.each_ref().map(|q| q.run(&graph, visits(MOST)));
            for (answer, expected) in answers.iter().zip(&expected) {
                if let Ok(answer) = answer {
                    assert_eq!(answer, expected);
                }
            }
            in_the_middle += usize::from(answers[0].is_err() && answers[1].is_ok());
        }
        println!("{arrow}: {in_the_middle} damaged places that only the longer query meets");
        assert!(in_the_middle > 100);
    }
}
/// A start whose chunk is lost is not a start that does not exist.
#[test]
fn a_lost_chunk_is_not_taken_for_a_miss() {
    let (store, tip) = small();
    let edit = Edit::RemoveEdge(40);
    let next = commit(&store, &[tip], &[edit]).unwrap();
    let mut only = Store::new();
    let segment = next.segment();
    only.attach(segment.bytes(), segment.pin(), Verify::Now)
        .unwrap();
    let graph = Graph::open(&only, next.pin()).unwrap();
    for start in ["(a)", "(a {id:1})", "(a {id:9})"] {
        let query = parse(&format!("MATCH {start}-[:FEEDS]->(b) RETURN b")).unwrap();
        assert_eq!(
            query.run(&graph, visits(MOST)),
            Err(Error::Incomplete.into()),
            "{start}"
        );
    }
}
