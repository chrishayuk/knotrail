#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Everything that operations can answer, across saving and opening: which candidates
//! are read, what is found under a topic, who goes on without a pending input, why
//! somebody waits, the version and the numerical rules.
#[path = "random/xorshift_high.rs"]
mod random;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "saved/shelf.rs"]
mod shelf;

use knotrail::{compute::*, ordered2::*, pin, Error, Pin};
use random::Random;
use scratch::Scratch;
use shelf::Shelf;
use std::collections::BTreeSet;

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};
/// Reads a candidate only if the observed number is odd, or the candidate is even.
const PICK: u64 = 5;
/// Depends on who is found under a topic.
const WATCH: u64 = 6;
/// Goes on without what is pending.
const GOES_ON: u64 = 7;
/// Says what it waits for by what it reads, and stops waiting once it is observed.
const WAITS: u64 = 3;
const LEARNS: u64 = 8;
const LAST: u64 = 9;
/// Added by learning, and found under the topic.
const BLOCKS: u64 = 20;

#[derive(Clone, Copy)]
struct Kinds {
    version: Pin,
    numerics: Option<Pin>,
    /// The method of [`METHODICAL`], and what it adds.
    method: u8,
    adds: u64,
}
const METHODICAL: [u64; 3] = [4, PICK, BLOCKS];
const KINDS: Kinds = Kinds {
    version: [1; 32],
    numerics: Some([2; 32]),
    method: 0,
    adds: 0,
};
impl Methods for Kinds {
    fn name(&self) -> Pin {
        pin(&[self.method])
    }
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin> {
        METHODICAL.contains(&node.id).then_some([self.method; 32])
    }
}
fn topic() -> Topic {
    Topic::new("blocks", &[])
}
impl Operations for Kinds {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        self.version
    }
    fn numerics(&self) -> Option<Pin> {
        self.numerics
    }
    fn methods(&self) -> Option<&dyn Methods> {
        Some(self)
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "BEFORE")
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == "MAYBE"
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<u64>, ()> {
        let all = call.observed.is_some_and(|v| v % 2 == 1);
        let edges = call.inputs.iter().map(|i| i.edge);
        let chosen = edges.filter(|e| self.is_candidate(e) && (all || e.id % 2 == 0));
        Ok(chosen.map(|e| e.id).collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, ()> {
        if call.node.record.label != "Waits" || call.observed.is_some() {
            return Ok(vec![]);
        }
        let read = call.inputs.iter().filter_map(|i| i.value()).sum::<u64>();
        Ok(vec![match read % 3 {
            0 => Wait::Observation,
            1 => Wait::Declaration,
            _ => Wait::Topic(topic()),
        }])
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.owner == GOES_ON
    }
    /// Half of the uses, so that both kinds occur.
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.id % 2 {
            0 => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        (node.record.label == "Blocks")
            .then(topic)
            .into_iter()
            .collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        (node.record.label == "Watch")
            .then(topic)
            .into_iter()
            .collect()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let mut sum = call.observed.copied().unwrap_or(0);
        for input in call.inputs {
            sum = 3 * sum
                + match input.read() {
                    Read::Value(value) => *value,
                    Read::BeforeStart => 100,
                    Read::Blocked => 200,
                    Read::Pending => 300,
                };
        }
        if call.node.record.label == "Watch" {
            let found = call.found(&topic()).unwrap();
            sum += found.iter().map(|node| 1000 * node.id).sum::<u64>();
        }
        if METHODICAL.contains(&call.node.id) {
            sum += self.adds;
        }
        Ok(sum % 1_000_003)
    }
}
impl Evolve for Kinds {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == LEARNS
    }
    /// Somebody appears under the topic, or goes, or a candidate is exchanged.
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        match value % 4 {
            0 => vec![],
            1 => vec![node(BLOCKS, "Blocks"), node(BLOCKS + 1, "Sum")],
            2 => vec![node(BLOCKS, "Sum"), node(BLOCKS + 1, "Blocks")],
            _ => vec![Edit::SetRow(PICK, picks(2))],
        }
    }
}
fn node(id: u64, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
}
fn wire(id: u64, target: u64, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    }
}
/// One candidate that is always read, and one that is read now and then.
fn picks(other: u64) -> Vec<EdgeDecl> {
    vec![wire(50, 4, "MAYBE"), wire(51, other, "MAYBE")]
}
fn base(which: u64) -> Vec<Edit> {
    let labels = [
        "Sum", "Sum", "Waits", "Sum", "Pick", "Watch", "Sum", "Sum", "Sum",
    ];
    let mut edits: Vec<_> = (1..).zip(labels).map(|(id, l)| node(id, l)).collect();
    if which == 1 {
        edits.push(node(BLOCKS + 2, "Blocks"));
    }
    let rows = [
        (WAITS, vec![wire(30, 1, "NOW")]),
        (4, vec![wire(40, 4, "BEFORE"), wire(41, 1, "NOW")]),
        (PICK, picks(1 + which % 2)),
        (WATCH, vec![wire(60, 5, "BEFORE")]),
        (GOES_ON, vec![wire(70, WAITS, "NOW"), wire(71, 4, "NOW")]),
        (LEARNS, vec![wire(80, 2, "NOW")]),
        (
            LAST,
            vec![
                wire(90, WAITS, "NOW"),
                wire(91, WATCH, "NOW"),
                wire(92, 5, "NOW"),
            ],
        ),
    ];
    edits.extend(rows.map(|(id, row)| Edit::SetRow(id, row)));
    edits
}
struct Numbers;
impl Codec for Numbers {
    type Value = u64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.draw() % below
    }
}
enum Run {
    Session(Session<Kinds>),
    Evolution(Evolution<Kinds>),
}
/// One of them, with a store of its own.
struct World {
    store: Store<'static>,
    bases: [Pin; 3],
    run: Run,
}
type Seen = Vec<(
    u64,
    u64,
    String,
    Option<Pin>,
    Option<Pin>,
    Result<BTreeSet<(u64, u64)>, Error>,
)>;
impl World {
    fn new(is_evolution: bool, kinds: Kinds) -> Self {
        let mut store = Store::new();
        let bases = [0, 1, 2].map(|which| {
            let first = commit(&store, &[], &base(which)).unwrap();
            first.admit(&mut store).unwrap()
        });
        let graph = Graph::open(&store, bases[0]).unwrap();
        let run = match is_evolution {
            true => Run::Evolution(Evolution::new(kinds, &graph, LIMITS).unwrap()),
            false => Run::Session(Session::new(kinds, &graph, LIMITS).unwrap()),
        };
        Self { store, bases, run }
    }
    fn session(&self) -> &Session<Kinds> {
        match &self.run {
            Run::Session(s) => s,
            Run::Evolution(e) => e.session(),
        }
    }
    fn take(&mut self, told: &Told) -> Result<(), String> {
        let Told { tick, node, .. } = *told;
        let base = self.bases[told.base];
        let values = told.values.iter().copied();
        let done = match &mut self.run {
            Run::Session(s) => {
                let g = Graph::open(&self.store, s.revision()).unwrap();
                let to = Graph::open(&self.store, base).unwrap();
                match told.choice {
                    0..=5 => s.observe(&g, values).map(|_| ()),
                    6 | 7 => s.intervene(&g, tick, node, told.value).map(|_| ()),
                    8 => s.withdraw(&g, tick, node).map(|_| ()),
                    9 => s.revise(&to).map(|_| ()),
                    _ => s.revise_from(&to, tick, None).map(|_| ()),
                }
            }
            Run::Evolution(e) => {
                let store = &mut self.store;
                match told.choice {
                    0..=5 => e.observe(store, values).map(|_| ()),
                    6 | 7 => e.intervene(store, tick, node, told.value).map(|_| ()),
                    8 => e.withdraw(store, tick, node).map(|_| ()),
                    _ => e.rebase(store, base).map(|_| ()),
                }
            }
        };
        done.map_err(|e| format!("{e:?}"))
    }
    fn settle(&mut self) {
        match &mut self.run {
            Run::Session(s) => {
                let g = Graph::open(&self.store, s.revision()).unwrap();
                s.settle(&g).unwrap();
            }
            Run::Evolution(e) => _ = e.settle(&self.store).unwrap(),
        }
    }
    /// Save it, and go on with what a new process would read.
    fn stop_and_go(&mut self, shelf: &Shelf<Numbers>, kinds: Kinds) {
        let store = &mut self.store;
        match &mut self.run {
            Run::Session(s) => {
                shelf.save(NAME, store, s).unwrap();
                *s = shelf.resume(NAME, kinds, store, LIMITS).unwrap().unwrap();
            }
            Run::Evolution(e) => {
                shelf.save_evolution(NAME, store, e).unwrap();
                let opened = shelf.resume_evolution(NAME, kinds, store, LIMITS);
                *e = opened.unwrap().unwrap();
            }
        }
    }
    fn seen(&self) -> (Vec<Pin>, Seen) {
        let s = self.session();
        let ticks = 0..s.ticks();
        let graphs: Vec<Pin> = ticks.map(|t| s.revision_at(t).unwrap()).collect();
        let mut seen = vec![];
        for (tick, graph) in (0..).zip(&graphs) {
            let g = Graph::open(&self.store, *graph).unwrap();
            let tip = Graph::open(&self.store, s.revision()).unwrap();
            for node in g.nodes().unwrap() {
                let status = format!("{:?}", s.status(tick, node.id));
                let blockers = s.blockers(&tip, tick, node.id);
                let (cause, provenance) = (s.cause(tick, node.id), s.provenance(tick, node.id));
                seen.push((tick, node.id, status, cause, provenance, blockers));
            }
        }
        (graphs, seen)
    }
}
struct Told {
    choice: u64,
    tick: u64,
    node: u64,
    value: Option<u64>,
    values: Vec<(u64, u64)>,
    base: usize,
}
impl Told {
    fn any(r: &mut Random, ticks: u64) -> Self {
        let mut values = vec![(1, r.next(9)), (2, r.next(9))];
        for node in [WAITS, PICK] {
            if r.next(2) == 0 {
                values.push((node, r.next(9)));
            }
        }
        Self {
            choice: r.next(11),
            tick: r.next(ticks + 1),
            node: [1, 2, WAITS, PICK][r.next(4) as usize],
            value: (r.next(3) > 0).then(|| r.next(9)),
            values,
            base: r.next(3) as usize,
        }
    }
}
/// How often the four answers mattered.
#[derive(Debug, Default)]
struct Met {
    refused: usize,
    /// Another choice of candidates than at the tick before.
    chosen: usize,
    /// Another occurrence under the topic than at the tick before, or none.
    found: usize,
    went_on: usize,
    /// Another reason to wait than at the tick before.
    reasons: usize,
    /// Nobody can say yet where the waiting starts.
    unknown: usize,
}
/// Compare a session that may have lost results with one that has all of them. It says
/// the same of whatever it holds, or that it does not know where the waiting starts.
/// Returns how often it does not where there is something to say: an empty answer, as
/// for one that does not wait, would be wrong there.
fn before_settling(now: &(Vec<Pin>, Seen), all: &(Vec<Pin>, Seen), what: &str) -> usize {
    assert_eq!(now.0, all.0, "{what}");
    let is_lost = now.1.iter().any(|seen| seen.2 == "Some(Lost)");
    let mut unknown = 0;
    for (now, all) in now.1.iter().zip(&all.1) {
        let at = format!("{what}: {} at {}", now.1, now.0);
        assert_eq!((now.0, now.1), (all.0, all.1), "{at}");
        assert!(all.5.is_ok(), "{at}");
        if now.3.is_some() {
            assert_eq!((&now.2, now.3, now.4), (&all.2, all.3, all.4), "{at}");
        }
        match &now.5 {
            Err(why) => {
                assert_eq!(*why, Error::Missing, "{at}");
                assert!(is_lost, "{at}");
                unknown += usize::from(all.5 != Ok(BTreeSet::new()));
            }
            // Nothing is said of one that is merely in doubt.
            Ok(blockers) if now.3.is_none() => assert!(blockers.is_empty(), "{at}"),
            blockers => assert_eq!(*blockers, all.5, "{at}"),
        }
    }
    unknown
}
impl Met {
    fn count(&mut self, world: &World) {
        let s = world.session();
        let mut last = (None, None, None);
        for tick in 0..s.ticks() {
            let g = Graph::open(&world.store, s.revision_at(tick).unwrap()).unwrap();
            let there = g.nodes().unwrap().into_iter();
            let there: Vec<_> = there
                .filter(|n| n.record.label == "Blocks")
                .map(|n| n.id)
                .collect();
            let mut picks = s.observed(PICK).map(Result::unwrap);
            let odd = picks.any(|o| o.tick == tick && o.value() % 2 == 1);
            let why = s.pending(tick).find(|(id, _)| *id == WAITS);
            let why = why.map(|(_, waits)| waits.to_vec());
            self.went_on += usize::from(why.is_some() && s.value(tick, GOES_ON).is_some());
            let now = (Some(odd), Some(there), why);
            self.chosen += usize::from(last.0.is_some() && last.0 != now.0);
            self.found += usize::from(last.1.is_some() && last.1 != now.1);
            self.reasons += usize::from(last.2.is_some() && now.2.is_some() && last.2 != now.2);
            last = now;
        }
    }
}
/// One goes on under each of two methods and never stops. A third is opened after every
/// call, now and then under the other method, and is what that one is.
fn never_differs(is_evolution: bool) {
    // An evolution has to learn the same under both. A session need not.
    let adds = if is_evolution { 0 } else { 7 };
    let kinds = [
        KINDS,
        Kinds {
            method: 1,
            adds,
            ..KINDS
        },
    ];
    let mut met = Met::default();
    let mut switched = 0;
    for seed in 0..24_u64 {
        let room = [ROOMY, 2000, 0][seed as usize % 3];
        let mut r = Random((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let scratch = Scratch::new();
        let shelf = Shelf::open(&scratch.0.join("graph"), Numbers, room);
        let mut ones = kinds.map(|kinds| World::new(is_evolution, kinds));
        let (mut twin, mut now) = (World::new(is_evolution, KINDS), 0);
        for call in 0..30 {
            let told = Told::any(&mut r, twin.session().ticks());
            let what = format!("seed {seed}, call {call}, choice {}", told.choice);
            let done = twin.take(&told);
            met.refused += usize::from(done.is_err());
            for one in &mut ones {
                assert_eq!(done, one.take(&told), "{what}");
                one.settle();
            }
            if told.choice > 8 {
                met.count(&ones[0]);
            }
            // Now and then what is in doubt stays so while it is saved.
            if r.next(3) > 0 {
                twin.settle();
            }
            let before = twin.seen();
            met.unknown += before_settling(&before, &ones[now].seen(), &what);
            let next = if r.next(3) == 0 { 1 - now } else { now };
            twin.stop_and_go(&shelf, kinds[next]);
            assert_eq!(shelf.sessions.rejected(), 0);
            switched += usize::from(next != now);
            if room == ROOMY && next == now {
                assert!(twin.seen() == before, "{what}: not what was saved");
            }
            now = next;
            // The next call meets it as it was opened, or settled.
            if r.next(3) > 0 {
                twin.settle();
                assert!(twin.seen() == ones[now].seen(), "{what}");
            }
        }
        twin.settle();
        assert!(twin.seen() == ones[now].seen(), "seed {seed}");
    }
    println!("{met:?}, {switched} switched");
    let all = [
        met.refused,
        met.chosen,
        met.found,
        met.went_on,
        met.reasons,
        met.unknown,
    ];
    assert!(all.iter().all(|n| *n > 10) && switched > 100, "{met:?}");
}
#[test]
fn a_session_answers_the_same_after_every_restart() {
    never_differs(false);
}
#[test]
fn an_evolution_answers_the_same_after_every_restart() {
    never_differs(true);
}
/// Nothing is read under it, nothing is saved over it, and with its own it goes on.
#[test]
fn another_version_or_other_numerical_rules_are_refused_by_name() {
    let others = [
        Kinds {
            version: [7; 32],
            ..KINDS
        },
        Kinds {
            numerics: Some([7; 32]),
            ..KINDS
        },
        // Declaring no rules any more is a change too.
        Kinds {
            numerics: None,
            ..KINDS
        },
    ];
    for is_evolution in [false, true] {
        let scratch = Scratch::new();
        let shelf = Shelf::open(&scratch.0.join("graph"), Numbers, ROOMY);
        let mut world = World::new(is_evolution, KINDS);
        let values = vec![(1, 1), (2, 1), (WAITS, 4)];
        for _ in 0..3 {
            let told = Told {
                choice: 0,
                tick: 0,
                node: 1,
                value: None,
                values: values.clone(),
                base: 0,
            };
            world.take(&told).unwrap();
        }
        world.stop_and_go(&shelf, KINDS);
        let before = world.seen();
        for other in others {
            let store = &mut world.store;
            let refused = match is_evolution {
                true => shelf.resume_evolution(NAME, other, store, LIMITS).err(),
                false => shelf.resume(NAME, other, store, LIMITS).err(),
            };
            let Some(Unopened::Unmade(Unmade::Contract { logged, given, .. })) = refused else {
                panic!("not refused by name");
            };
            assert_eq!(*logged, ExecutionContract::of(&KINDS, &Numbers));
            assert_eq!(*given, ExecutionContract::of(&other, &Numbers));
            // A new one under them does not take its place.
            let graph = Graph::open(&world.store, world.bases[0]).unwrap();
            let taken = match is_evolution {
                true => {
                    let mut e = Evolution::new(other, &graph, LIMITS).unwrap();
                    shelf.save_evolution(NAME, &world.store, &mut e)
                }
                false => {
                    let mut s = Session::new(other, &graph, LIMITS).unwrap();
                    shelf.save(NAME, &world.store, &mut s)
                }
            };
            assert!(taken.is_err());
        }
        world.stop_and_go(&shelf, KINDS);
        assert!(world.seen() == before);
    }
}
