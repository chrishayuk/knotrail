//! What the tests of faults share: the pupil's first graph, the comparison
//! with the plain loop, and the keys of its places.
use crate::{
    plain::{self, Learned},
    pupil::{first, Bytes, Pupil, AGO, BEFORE, FLAG, LEARNER, NOTE, SCALED, SCORE, TOKEN, WATCH},
    shelf::Shelf,
};
use knotrail::{
    compute::{Evolution, Options, Session},
    ordered2::{commit, Graph, Outgoing, Store, Value},
    Id, Pin,
};
use knotrail_qualify::expect::{key, Expected, Shown, Tally};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Debug,
    fs,
    ops::Range,
    path::PathBuf,
    process,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

pub type Check<T> = Result<T, String>;
pub const NAME: &str = "pupil";
/// Bytes of results that a repository may keep.
const ROOM: u64 = 1 << 30;

pub fn said(error: impl Debug) -> String {
    format!("{error:?}")
}
fn ago(edge: &Outgoing<'_>) -> u64 {
    match edge.record.get(AGO) {
        Some(Value::Uint(ago)) => ago,
        _ => 0,
    }
}
/// What a graph has learned, read from its rows without the engine.
pub fn learned(graph: &Graph<'_>) -> Check<Learned> {
    let edge = |id: Id, slot: usize| -> Check<(u64, u64)> {
        let row = graph.row(id).map_err(said)?;
        let found = row
            .uses()
            .get(slot)
            .ok_or(format!("{id} has no use {slot}"))?;
        Ok((found.weight as u64, ago(found)))
    };
    let reads = |id: Id| graph.row(id).ok().map(|row| !row.uses().is_empty());
    Ok(Learned {
        scale: edge(SCALED, 0)?.0,
        gains: [edge(SCORE, 0)?.0, edge(SCORE, 1)?.0],
        back: edge(BEFORE, 0)?.1,
        raised: reads(FLAG) == Some(true),
        note: reads(NOTE),
    })
}
/// A store with the first graph, and the count of the pupil's own runs.
pub struct Bench {
    pub store: Store<'static>,
    pub first: Pin,
    pub tally: Arc<Tally>,
}
impl Bench {
    pub fn new() -> Check<Self> {
        let mut store = Store::new();
        let first = commit(&store, &[], &first()).map_err(said)?;
        let first = first.admit(&mut store).map_err(said)?;
        Ok(Self {
            store,
            first,
            tally: Arc::default(),
        })
    }
    pub fn pupil(&self) -> Pupil {
        Pupil {
            tally: self.tally.clone(),
        }
    }
    pub fn begin(&self, options: Options) -> Check<Evolution<Pupil>> {
        let graph = Graph::open(&self.store, self.first).map_err(said)?;
        Evolution::new(self.pupil(), &graph, options).map_err(said)
    }
    /// Runs since the given count.
    pub fn since(&self, before: u64) -> u64 {
        self.tally.so_far() - before
    }
}
fn graph_at<'s>(session: &Session<Pupil>, store: &'s Store<'s>, tick: u64) -> Check<Graph<'s>> {
    let revision = session
        .revision_at(tick)
        .ok_or(format!("no graph at {tick}"))?;
    Graph::open(store, revision).map_err(said)
}
/// Every value and every graph of some ticks is that of the plain loop, and
/// what is learned after the last tick too. Returns how many values that are.
pub fn agree(
    session: &Session<Pupil>,
    store: &Store<'_>,
    tokens: &[u64],
    ticks: Range<u64>,
) -> Check<usize> {
    let (plain, after) = plain::run(tokens);
    if session.ticks() as usize != plain.len() {
        return Err(format!("{} ticks, not {}", session.ticks(), plain.len()));
    }
    let mut compared = 0;
    for at in ticks {
        let tick = &plain[at as usize];
        let graph = graph_at(session, store, at)?;
        let found = learned(&graph)?;
        if found != tick.learned {
            let expected = tick.learned;
            return Err(format!(
                "tick {at} ran on {found:?}, the plain loop on {expected:?}"
            ));
        }
        let ids = graph.nodes().map_err(said)?;
        if !ids.iter().map(|node| &node.id).eq(tick.values.keys()) {
            return Err(format!(
                "tick {at} has other occurrences than the plain loop"
            ));
        }
        for (id, value) in &tick.values {
            let found = session.value(at, *id);
            if found != Some(value) {
                return Err(format!(
                    "{id} at tick {at} is {found:?}, the plain loop has {value}"
                ));
            }
            compared += 1;
        }
    }
    let tip = Graph::open(store, session.revision()).map_err(said)?;
    match learned(&tip)? == after {
        true => Ok(compared),
        false => Err("the last graph is not what the plain loop learned".into()),
    }
}
/// Give the places of some ticks their keys, from the graphs and the plain
/// loop. Returns how many of the keys no place had before.
pub fn note(
    expected: &mut Expected,
    session: &Session<Pupil>,
    store: &Store<'_>,
    tokens: &[u64],
    ticks: Range<u64>,
) -> Check<u64> {
    let (plain, _) = plain::run(tokens);
    let mut new = 0;
    for at in ticks {
        let tick = &plain[at as usize];
        let graph = graph_at(session, store, at)?;
        for (id, value) in &tick.values {
            let observed = (*id == TOKEN).then(|| value.to_le_bytes());
            let found = [u8::from(*id == WATCH && tick.learned.raised)];
            let shown = |edge: &Outgoing<'_>| match at.checked_sub(ago(edge)) {
                Some(then) => Shown::Value(
                    plain[then as usize].values[&edge.target]
                        .to_le_bytes()
                        .to_vec(),
                ),
                None => Shown::BeforeStart,
            };
            let observed = observed.as_ref().map(|bytes| &bytes[..]);
            let key = key(&graph, *id, observed, &found, shown).map_err(said)?;
            new += u64::from(expected.note(at, *id, key));
        }
    }
    Ok(new)
}
/// The declaration and row of an occurrence without what its uses show, or
/// None if the graph lacks it.
fn row_of(graph: &Graph<'_>, id: Id) -> Option<Pin> {
    key(graph, id, None, &[], |_| Shown::Blocked).ok()
}
/// The fewest and the most operations that a new tick can make the engine
/// look at, from the graphs and the keys alone.
///
/// It has to look wherever a place depends on something else than one tick
/// before. It may look at what a token, a delayed use, a lesson or a topic can
/// reach within the tick, and at nothing else.
pub fn reach(
    expected: &Expected,
    session: &Session<Pupil>,
    store: &Store<'_>,
    learned: [Learned; 2],
    tick: u64,
) -> Check<[u64; 2]> {
    let graph = graph_at(session, store, tick)?;
    let nodes = graph.nodes().map_err(said)?;
    let last = match tick.checked_sub(1) {
        Some(last) => Some(graph_at(session, store, last)?),
        None => None,
    };
    let mut readers: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    let (mut seeds, mut fewest) = (vec![], 0);
    for node in &nodes {
        let row = graph.row(node.id).map_err(said)?;
        for edge in row.uses().iter().filter(|edge| ago(edge) == 0) {
            readers.entry(edge.target).or_default().push(node.id);
        }
        let is_delayed = row.uses().iter().any(|edge| ago(edge) > 0);
        let before = last.as_ref().and_then(|last| row_of(last, node.id));
        let is_rewritten = before != row_of(&graph, node.id);
        let hears = node.id == WATCH && (last.is_none() || learned[0].raised != learned[1].raised);
        if node.id == TOKEN || is_delayed || is_rewritten || hears {
            seeds.push(node.id);
        }
        let now = expected.at(tick, node.id);
        let then = tick
            .checked_sub(1)
            .and_then(|last| expected.at(last, node.id));
        fewest += u64::from(now != then);
    }
    let mut reached = BTreeSet::new();
    while let Some(id) = seeds.pop() {
        if reached.insert(id) {
            seeds.extend(readers.get(&id).into_iter().flatten());
        }
    }
    Ok([fewest, reached.len() as u64])
}
/// How many places the learner needs at all ticks together: itself and
/// everything that it reads, through delayed uses too. Deriving the learned
/// graphs again has to look at these and at nothing else.
pub fn needed(session: &Session<Pupil>, store: &Store<'_>) -> Check<u64> {
    let mut places = BTreeSet::new();
    let mut todo: Vec<(u64, Id)> = (0..session.ticks()).map(|tick| (tick, LEARNER)).collect();
    while let Some((tick, id)) = todo.pop() {
        if !places.insert((tick, id)) {
            continue;
        }
        let row = graph_at(session, store, tick)?.row(id).map_err(said)?;
        let read = |edge: &Outgoing<'_>| Some((tick.checked_sub(ago(edge))?, edge.target));
        todo.extend(row.uses().iter().filter_map(read));
    }
    Ok(places.len() as u64)
}
/// A directory for a repository, removed when this goes.
pub struct Place(PathBuf);
impl Place {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "knotrail-faults-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Relaxed)
        );
        let path = env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    /// The sessions that are saved here, as a new process would open them.
    pub fn open(&self) -> Shelf<Bytes> {
        Shelf::open(&self.0.join("graph"), Bytes, ROOM)
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
