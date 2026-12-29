#![cfg(feature = "compute")]
//! **No call under a limit on held ticks needs room that grows with the history.** This
//! counts the values that are alive.
use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

static LIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

struct Counted(u64);
impl Counted {
    fn new(value: u64) -> Self {
        MOST.fetch_max(LIVE.fetch_add(1, SeqCst) + 1, SeqCst);
        Self(value)
    }
}
impl Drop for Counted {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, SeqCst);
    }
}
/// Adds what it reads to what was observed. A use named CHOSEN is read by choice, so
/// nobody can tell beforehand.
struct Sums;
const YESTERDAY: &str = "YESTERDAY";
const CHOSEN: &str = "CHOSEN";
const BACK: u64 = 10;
impl Operations for Sums {
    type Value = Counted;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.label {
            YESTERDAY => 1,
            CHOSEN => BACK,
            _ => 0,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == CHOSEN
    }
    fn identity(&self, value: &Counted) -> Pin {
        pin(&value.0.to_le_bytes())
    }
    fn run(&self, call: Call<'_, Counted>) -> Result<Counted, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        let own = call.observed.map_or(call.node.id, |value| value.0);
        Ok(Counted::new(
            read.fold(own, |sum, x| sum.wrapping_mul(3).wrapping_add(x.0)),
        ))
    }
}
const NODES: Id = 6;
const HELD: u64 = 3;
type Both = [Session<Sums>; 2];

/// Each reads the one before it, and itself earlier.
fn graph(store: &mut Store<'_>, label: &str) -> Pin {
    let body = |name| Body::new(name, 1, &[]).unwrap();
    let mut edits: Vec<_> = (1..=NODES)
        .map(|id| Edit::PutNode(id, body("Sum")))
        .collect();
    for id in 1..=NODES {
        let edge = |number, target, label| EdgeDecl {
            id: number,
            target,
            port: 0,
            weight: 1.0,
            body: body(label),
        };
        let mut row = vec![edge(100 + id, id, label)];
        row.extend((id > 1).then(|| edge(200 + id, id - 1, "READS")));
        edits.push(Edit::SetRow(id, row));
    }
    let prepared = commit(store, &[], &edits).unwrap();
    prepared.admit(store).unwrap()
}
fn history(graph: &Graph<'_>, ticks: u64, held_ticks: u64) -> Session<Sums> {
    let options = Options {
        held_ticks,
        ..Options::DEFAULT
    };
    let mut session = Session::new(Sums, graph, options).unwrap();
    for tick in 0..ticks {
        session.observe(graph, [(1, Counted::new(tick))]).unwrap();
    }
    session
}
/// How many more values were alive at once during this than before it.
fn most(run: impl FnOnce()) -> usize {
    let before = LIVE.load(SeqCst);
    MOST.store(before, SeqCst);
    run();
    MOST.load(SeqCst) - before
}
fn assert_same(both: &Both, tick: u64, name: &str) {
    let [whole, limited] = both.each_ref().map(|s| {
        let value = |id| s.value(tick, id).map(|value| value.0);
        (value(NODES), s.cause(tick, NODES), s.spent().logical)
    });
    assert!(whole.0.is_some(), "{name}");
    assert_eq!(whole, limited, "{name}");
}
/// The session with the limit comes second, and only that one is measured.
fn calls(label: &str, ticks: u64, skips: bool) -> Vec<(&'static str, usize)> {
    let mut store = Store::new();
    let tip = graph(&mut store, label);
    let graph = Graph::open(&store, tip).unwrap();
    let mut both = [u64::MAX, HELD].map(|held| history(&graph, ticks, held));
    for session in both.iter_mut().filter(|_| skips) {
        assert!(session.skip_provenance(&graph).unwrap());
    }
    // So that both depend on the tick that is changed, whatever the delay.
    let (last, back) = (ticks - 1, ticks - 101);
    let first = last % BACK;
    let mut out = vec![];
    let mut call = |name, both: &mut Both, run: &dyn Fn(&mut Session<Sums>)| {
        run(&mut both[0]);
        out.push((name, most(|| run(&mut both[1]))));
    };
    call("demand", &mut both, &|s| {
        _ = s.demand(&graph, back, [NODES]).unwrap();
    });
    assert_same(&both, back, "demand");
    call("probe", &mut both, &|s| {
        s.probe(|probe| {
            let changed = probe.intervene(&graph, first, 1, Some(Counted::new(7)));
            changed.unwrap();
        });
    });
    assert_same(&both, last, "probe");
    call("correction", &mut both, &|s| {
        let changed = s.intervene(&graph, first, 1, Some(Counted::new(9)));
        changed.unwrap();
    });
    assert_same(&both, last, "correction");
    for s in &mut both {
        s.change_options(|options| options.evaluation = Evaluation::OnDemand);
        let changed = s.intervene(&graph, first, 1, Some(Counted::new(11)));
        changed.unwrap();
    }
    call("on demand", &mut both, &|s| {
        _ = s.demand(&graph, last, [NODES]).unwrap();
    });
    assert_same(&both, last, "on demand");
    for s in &mut both {
        let changed = s.intervene(&graph, first, 1, Some(Counted::new(12)));
        changed.unwrap();
    }
    call("settle", &mut both, &|s| _ = s.settle(&graph).unwrap());
    assert_same(&both, last, "settle");
    out
}
#[test]
fn no_call_holds_more_for_a_longer_history() {
    let mut wrong = vec![];
    let kinds = [YESTERDAY, CHOSEN].map(|label| [(label, false), (label, true)]);
    // If provenance is skipped, a change stops where values stay, and here it never does.
    for (label, skips) in kinds.into_iter().flatten() {
        let [short, long] = [200, 800].map(|ticks| calls(label, ticks, skips));
        for ((name, short), (_, long)) in short.into_iter().zip(long) {
            println!("{label} {skips} {name}: {short} at 200 ticks, {long} at 800");
            // Four times the history would be hundreds more.
            if long > short + short / 4 {
                wrong.push(format!("{label} {skips} {name}: {short} and then {long}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
