#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a repository holds of the results of a session when there is not room for all.
#[path = "saved/desk.rs"]
mod desk;
#[path = "random/congruential_one.rs"]
mod random;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use desk::{Desk, NAME, ROOMY};
use knotrail::{
    compute::{Call, Codec, Evaluation, Operations, Session, Sessions},
    ordered2::{commit, Body, Durability, Edit, Graph, Repository, Store},
    pin, Pin,
};
use random::Random;
use saved::{live, Sums, LIMITS, NODES, UNLUCKY};
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

/// Bytes that a result takes besides its value, and the row that says where it holds.
const RESULT: u64 = 121;
const ROW: u64 = 72;
/// The same with a provenance that is not its cause.
const LONG_ROW: u64 = 104;

/// Shows whatever it was told, however long.
struct Texts;
impl Operations for Texts {
    type Value = Vec<u8>;
    type Error = ();
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn run(&self, call: Call<'_, Vec<u8>>) -> Result<Vec<u8>, ()> {
        Ok(call.observed.cloned().unwrap_or_default())
    }
    fn identity(&self, value: &Vec<u8>) -> Pin {
        pin(value)
    }
}
/// Counts what it is asked to write.
#[derive(Default)]
struct Plain(Arc<AtomicUsize>);
impl Codec for Plain {
    type Value = Vec<u8>;
    fn version(&self) -> Pin {
        pin(b"the bytes themselves")
    }
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        self.0.fetch_add(1, Ordering::Relaxed);
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
/// Two occurrences with a text each, saved under a limit.
struct Library {
    _scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    tip: Pin,
    sessions: Arc<Sessions<Plain>>,
    /// How many values were made ready to be written.
    encoded: Arc<AtomicUsize>,
}
impl Library {
    fn new(room: u64) -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let node = |id| Edit::PutNode(id, Body::new("Text", 1, &[]).unwrap());
        let prepared = commit(&store, &[], &[node(1), node(2)]).unwrap();
        let tip = repo.publish("graph", &prepared, &[]).unwrap();
        prepared.admit(&mut store).unwrap();
        let codec = Plain::default();
        let encoded = codec.0.clone();
        let sessions = Arc::new(Sessions::of(&mut repo, codec, room).unwrap());
        Self {
            _scratch: scratch,
            repo,
            store,
            tip,
            sessions,
            encoded,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    /// Save, and say how many bytes are held then.
    fn save(&mut self, s: &mut Session<Texts>) -> u64 {
        self.sessions.save(&mut self.repo, NAME, s).unwrap();
        self.sessions.held(&self.repo).unwrap()
    }
    /// Another program opens it and settles. Says how much ran again for that.
    fn reopened(&self) -> (Session<Texts>, u64) {
        let (sessions, store) = (&self.sessions, &self.store);
        let opened = sessions.open(&self.repo, NAME, Texts, store, LIMITS);
        let mut again = opened.unwrap().unwrap();
        again.settle(&self.graph()).unwrap();
        let ran = again.spent().physical.operations;
        (again, ran)
    }
}
/// What results of these lengths take with their rows.
fn taken(lengths: &[u64]) -> u64 {
    lengths.iter().map(|length| ROW + RESULT + length).sum()
}
/// The session that had no room for it does not try again. Whoever opens it finds
/// that it is missing, and saves it.
#[test]
fn a_result_is_saved_once_there_is_room_for_it() {
    for shorter in [1, 2] {
        let mut library = Library::new(900);
        let g = library.graph();
        let mut s = Session::new(Texts, &g, LIMITS).unwrap();
        s.observe(&g, [(1, vec![1; 300]), (2, vec![2; 300])])
            .unwrap();
        assert_eq!(library.save(&mut s), taken(&[300]));
        let (mut s, ran) = library.reopened();
        assert_eq!(ran, 1);
        s.intervene(&library.graph(), 0, shorter, Some(vec![9]))
            .unwrap();
        assert_eq!(library.save(&mut s), taken(&[300, 1]));
        assert_eq!(library.reopened().1, 0);
    }
}
#[test]
fn what_was_dropped_for_something_large_comes_back_after_it() {
    let mut library = Library::new(900);
    let g = library.graph();
    let mut s = Session::new(Texts, &g, LIMITS).unwrap();
    s.observe(&g, [(1, vec![1; 40]), (2, vec![2; 40])]).unwrap();
    assert_eq!(library.save(&mut s), taken(&[40, 40]));
    s.observe(&library.graph(), [(1, vec![3; 370])]).unwrap();
    assert_eq!(library.save(&mut s), taken(&[370, 0]));
    let (mut s, ran) = library.reopened();
    assert_eq!(ran, 2);
    s.intervene(&library.graph(), 1, 1, Some(vec![9])).unwrap();
    assert_eq!(library.save(&mut s), taken(&[40, 40, 1, 0]));
    assert_eq!(library.reopened().1, 0);
}
/// One that is larger than all the room keeps out nothing but itself.
#[test]
fn a_result_that_is_too_large_leaves_the_room_to_others() {
    let mut library = Library::new(900);
    let g = library.graph();
    let mut s = Session::new(Texts, &g, LIMITS).unwrap();
    s.observe(&g, [(1, vec![1; 1_000]), (2, vec![2; 40])])
        .unwrap();
    assert_eq!(library.save(&mut s), taken(&[40]));
    assert_eq!(library.reopened().1, 1);
}
/// A few that find no room can be large ones. After so many the rest is not tried.
#[test]
fn what_has_no_room_is_not_gone_through() {
    const MISFITS: usize = 16;
    const TICKS: u8 = 200;
    let mut library = Library::new(900);
    let mut s = Session::new(Texts, &library.graph(), LIMITS).unwrap();
    for tick in 0..TICKS {
        let mut large = vec![tick; 1_000];
        large[0] = 1;
        s.observe(&library.graph(), [(1, large)]).unwrap();
    }
    library.encoded.store(0, Ordering::Relaxed);
    library.save(&mut s);
    // What the session was told is always written.
    let encoded = library.encoded.load(Ordering::Relaxed) - usize::from(TICKS);
    assert!((MISFITS..MISFITS + 3).contains(&encoded), "{encoded}");
}
/// Bytes of the results that hold and of the rows that say where.
fn needed(desk: &Desk) -> u64 {
    let results = format!(
        "SELECT ifnull(sum({RESULT}+length(value)),0) FROM knotrail_result WHERE holders>0"
    );
    let rows = format!(
        "SELECT ifnull(sum(iif(provenance IS NULL,{ROW},{LONG_ROW})),0) FROM knotrail_placed"
    );
    (desk.count(&results) + desk.count(&rows)) as u64
}
/// The same history with room for everything says how much there is to hold. A
/// session that had to leave something out saves it again only after opening.
#[test]
fn whatever_fits_is_held_and_the_rest_only_runs_again() {
    let (mut full, mut fits) = (0, 0);
    for seed in 0..18 {
        let mut r = Random(seed);
        let mut below = |n: u64| r.draw() % n;
        let room = [0, 1_200, 4_800, 9_600, 16_000, ROOMY][seed as usize % 6];
        let (mut desk, mut roomy) = (Desk::new(), Desk::new());
        let (mut sessions, all) = (desk.sessions(room), roomy.sessions(ROOMY));
        let [mut s, mut twin] =
            [&desk, &roomy].map(|desk| Session::new(Sums, &desk.graph(), LIMITS).unwrap());
        let mut is_short = false;
        for _ in 0..40 {
            for _ in 0..below(3) {
                let (node, value) = (1 + below(NODES), below(UNLUCKY + 1));
                let (tick, kind) = (below(s.ticks().max(1)), below(5));
                let done = [(&mut s, &desk), (&mut twin, &roomy)].map(|(s, desk)| {
                    let g = desk.graph();
                    match kind {
                        0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                        1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                        _ => s.observe(&g, [(node, value)]),
                    }
                    .is_ok()
                });
                assert_eq!(done[0], done[1]);
            }
            if below(10) == 0 {
                sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
                sessions = desk.sessions(room);
                s = desk.open(&sessions, LIMITS);
                s.settle(&desk.graph()).unwrap();
                s.change_options(|o| o.evaluation = Evaluation::default());
                is_short = false;
            }
            sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
            all.save(&mut roomy.repo, NAME, &mut twin).unwrap();
            desk.audit().unwrap();
            let (needed, held) = (needed(&roomy), sessions.held(&desk.repo).unwrap());
            assert!(held <= room);
            let anew = desk.sessions(room);
            let mut again = desk.open(&anew, LIMITS);
            again.settle(&desk.graph()).unwrap();
            assert_eq!(live(&again), live(&twin));
            let ran = again.spent().physical.operations;
            is_short |= needed > room;
            if !is_short {
                assert_eq!(ran, 0, "seed {seed}: {needed} of {room}");
                fits += usize::from(room < ROOMY);
            } else {
                // One more would not fit. If only its row had to go, nothing runs again.
                assert!(held + LONG_ROW + RESULT + 8 > room, "{held} of {room}");
                full += usize::from(ran > 0);
            }
        }
    }
    assert!(full > 100 && fits > 100, "{full} {fits}");
}
