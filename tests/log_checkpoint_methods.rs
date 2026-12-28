#![cfg(feature = "compute")]
//! Methods that changed since a checkpoint was made. See [`Operations::methods`].
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;

use knotrail::{compute::*, ordered2::*, Id, Pin};
use learning::{base, build, LIMITS};
use logged::{seen, Bits, Pupil, Seen, LINEAGE, PROMPT, WAITS};

const FREE: Budget = Budget::UNLIMITED;
const OCCURRENCES: Id = 8;
/// No graph has it.
const ABSENT: Id = 99;
const VALUES: [f64; 4] = [1.0, 0.5, 0.375, 0.25];

/// A method of its own for one occurrence, or none at all.
fn with(node: Option<Id>) -> Pupil {
    Pupil {
        method: node.map(|node| (node, [9; 32])),
        ..Pupil::default()
    }
}
fn name(node: Option<Id>) -> Option<Pin> {
    with(node).methods().map(Methods::name)
}
/// Every way to have other methods than none.
fn others() -> impl Iterator<Item = Option<Id>> {
    (1..=OCCURRENCES).chain([ABSENT]).map(Some)
}
struct Run {
    store: Store<'static>,
    first: Pin,
    log: Log,
}
impl Run {
    fn new(node: Option<Id>) -> Self {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let mut session = Session::new(with(node), &graph, LIMITS).unwrap();
        told(&mut session, &graph);
        let (log, saved) = Log::of(LINEAGE, "pupil", &Bits, &session).unwrap();
        session.hand_over(saved).unwrap();
        let mut run = Self { store, first, log };
        run.mark(&mut session);
        run
    }
    fn save(&mut self, session: &mut Session<Pupil>) {
        let saved = self.log.add(&Bits, session).unwrap();
        session.hand_over(saved).unwrap();
    }
    /// Make a checkpoint that counts. Returns its entry.
    fn mark(&mut self, session: &mut Session<Pupil>) -> u64 {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let checkpoint = session.checkpoint(&graph, &Bits).unwrap();
        self.save(session);
        self.log.attach(checkpoint).unwrap();
        let entry = self.log.entries().last().unwrap().number();
        let node = session.operations().method.map(|(node, _)| node);
        let receipt = self.verify(entry, node).unwrap();
        assert_eq!((receipt.finding, receipt.methods), (None, name(node)));
        assert_eq!(Receipt::decode(&receipt.encode()).unwrap(), receipt);
        assert_eq!(session.admit(&receipt), Ok(true));
        self.save(session);
        entry
    }
    fn verify(&self, entry: u64, node: Option<Id>) -> Result<Receipt, Unmade<learning::Blown>> {
        let log = &self.log;
        log.verify_session(entry, with(node), &Bits, &self.store, LIMITS, FREE)
    }
    fn session(&self, log: &Log, node: Option<Id>) -> Session<Pupil> {
        let made = log.session(with(node), &Bits, &self.store, LIMITS, FREE);
        made.unwrap()
    }
    /// All that a session shows which was made from this log and goes on.
    fn goes_on(&self, log: &Log, node: Option<Id>) -> Seen {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let mut made = self.session(log, node);
        made.settle(&graph).unwrap();
        let ticks = made.ticks();
        for (tick, id) in (0..ticks).flat_map(|t| (1..=OCCURRENCES).map(move |id| (t, id))) {
            if made.status(tick, id) == Some(Status::Lost) {
                made.demand(&graph, tick, [id]).unwrap();
            }
        }
        made.observe(&graph, [(PROMPT, 2.0), (WAITS, 1.0)]).unwrap();
        seen(&made)
    }
    /// The same log without any checkpoint.
    fn bare(&self) -> Log {
        let entries = self.log.entries().iter();
        Log::read(entries.map(|e| (e.as_bytes().to_vec(), e.digest()))).unwrap()
    }
}
fn told(session: &mut Session<Pupil>, graph: &Graph<'_>) {
    for value in VALUES {
        session
            .observe(graph, [(PROMPT, value), (WAITS, 1.0)])
            .unwrap();
    }
}
/// Also if the methods were there before and now are not, and if the one that has
/// another method is in no graph. Only the name can tell that.
#[test]
fn no_result_of_another_method_is_taken_from_a_checkpoint() {
    let of = |made: Option<Id>, now: Option<Id>| {
        let run = Run::new(made);
        let serving = run.log.serving(name(now)).unwrap();
        assert_eq!(serving.goes_on_from, None);
        assert_eq!(serving.other_methods.len(), 1);
        assert!(serving.lost.is_empty() && serving.stranded.is_empty());
        assert!(
            run.goes_on(&run.log, now) == run.goes_on(&run.bare(), now),
            "made under {made:?} and used under {now:?}"
        );
    };
    others().for_each(|node| of(None, node));
    others().for_each(|node| of(node, None));
    of(Some(1), Some(2));
}
/// The checkpoint is sound, so nothing may be said against it.
#[test]
fn verifying_under_other_methods_is_refused() {
    let run = Run::new(None);
    let entry = run.log.serving(None).unwrap().goes_on_from.unwrap();
    for node in others() {
        let refused = run.verify(entry, node).unwrap_err();
        assert_eq!(refused, Unmade::OtherMethods { entry });
    }
    let entry = Run::new(Some(3)).log.serving(name(Some(3))).unwrap();
    let entry = entry.goes_on_from.unwrap();
    let refused = Run::new(Some(3)).verify(entry, None).unwrap_err();
    assert_eq!(refused, Unmade::OtherMethods { entry });
}
/// Each of two methods goes on from its own checkpoints, and none builds on one of
/// the other.
#[test]
fn checkpoints_of_two_methods_stand_beside_each_other() {
    let mut run = Run::new(None);
    let graph = |run: &Run| run.first;
    let first = run.log.serving(None).unwrap().goes_on_from;
    let mut marked = vec![first];
    for node in [Some(3), None, Some(3)] {
        let mut session = run.session(&run.log, node);
        {
            let graph = Graph::open(&run.store, graph(&run)).unwrap();
            session.settle(&graph).unwrap();
            told(&mut session, &graph);
        }
        run.save(&mut session);
        marked.push(Some(run.mark(&mut session)));
        for now in [None, Some(3)] {
            let serving = run.log.serving(name(now)).unwrap();
            let mut last = marked.iter().skip(usize::from(now.is_some())).step_by(2);
            assert_eq!(serving.goes_on_from, *last.next_back().unwrap());
            assert!(serving.lost.is_empty() && serving.stranded.is_empty());
            assert!(run.goes_on(&run.log, now) == run.goes_on(&run.bare(), now));
        }
    }
}
