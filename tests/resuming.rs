#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What going on costs after a restart, and that nothing is lost by it.
mod saved;

use knotrail::{
    compute::{Call, Evaluation, Evolution, Evolve, Operations, Options, Session, Unresumed},
    ordered2::{commit, Body, EdgeDecl, Edit, Failure, Graph, Occurrence, Outgoing, Store},
    pin, Error, Id, Pin,
};
use rusqlite::types::Value;
use saved::*;

/// Results that hold, by whether the file has them as in use.
fn in_use(file: &File, s: &Session<Sums>) -> Vec<bool> {
    let used = file.rows("SELECT cause FROM compute_result WHERE used>0");
    let is_used = |cause: &Value| used.iter().any(|row| row[0] == *cause);
    live(s).iter().map(is_used).collect()
}

#[test]
fn a_save_after_a_restart_writes_only_what_is_new() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let before = observed(&g, 0..12);
    file.open(ROOMY).save(NAME, &before).unwrap();

    let archive = file.open(ROOMY);
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    s.observe(&g, [(1, 5)]).unwrap();
    file.run("CREATE TABLE writes(what TEXT) STRICT");
    for event in ["INSERT", "UPDATE", "DELETE"] {
        file.run(&format!(
            "CREATE TRIGGER noted_{event} AFTER {event} ON compute_result
             BEGIN INSERT INTO writes VALUES('{event}'); END"
        ));
    }
    archive.save(NAME, &s).unwrap();
    let writes = file.rows("SELECT what,count(*) FROM writes GROUP BY what");
    let new = vec![Value::Text("INSERT".into()), Value::Integer(NODES as i64)];
    assert_eq!(writes, [new]);
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
/// Results that were replaced are the first to go, until they hold again.
#[test]
fn what_holds_again_after_a_restart_is_in_use_again() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let mut before = observed(&g, [1, 2, 3]);
    let archive = file.open(ROOMY);
    archive.save(NAME, &before).unwrap();
    let first = live(&before);
    before.intervene(&g, 0, 1, Some(99)).unwrap();
    archive.save(NAME, &before).unwrap();
    assert_ne!(live(&before), first);

    let archive = file.open(ROOMY);
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    s.intervene(&g, 0, 1, None).unwrap();
    assert_eq!(live(&s), first);
    assert!(in_use(&file, &s).contains(&false));
    archive.save(NAME, &s).unwrap();
    assert!(!in_use(&file, &s).contains(&false));
}
const ON_DEMAND: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..LIMITS
};
/// The file is full. Every process reads back the results of one occurrence and
/// never those of the others, adds a tick and saves.
#[test]
fn what_every_restart_reads_back_is_not_the_first_to_go() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, 0..12)).unwrap();
    let full = file.open(ROOMY).held().unwrap();
    let mut ran = vec![];
    for round in 0..6 {
        let archive = file.open(full);
        let resumed = archive.resume(NAME, Sums, &store, ON_DEMAND);
        let mut s = resumed.unwrap().unwrap();
        s.demand(&g, s.ticks() - 1, [1]).unwrap();
        ran.push(s.spent().physical.operations);
        s.observe(&g, [(1, 100 + round)]).unwrap();
        s.demand(&g, s.ticks() - 1, [1]).unwrap();
        archive.save(NAME, &s).unwrap();
    }
    assert_eq!(ran, [0; 6], "operations that ran again after each restart");
}
/// The first save after reading back finds room, and only a later one does not.
#[test]
fn what_was_read_back_is_still_known_when_room_gets_short() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, 0..12)).unwrap();
    let held = file.open(ROOMY).held().unwrap();
    // Eight bytes for each result. One tick on demand adds one of them.
    let archive = file.open(held + 8);
    let resumed = archive.resume(NAME, Sums, &store, ON_DEMAND);
    let mut s = resumed.unwrap().unwrap();
    s.demand(&g, s.ticks() - 1, [1]).unwrap();
    for value in 0..12 {
        s.observe(&g, [(1, 100 + value)]).unwrap();
        s.demand(&g, s.ticks() - 1, [1]).unwrap();
        archive.save(NAME, &s).unwrap();
    }
    let resumed = file.open(held + 8).resume(NAME, Sums, &store, ON_DEMAND);
    let mut again = resumed.unwrap().unwrap();
    again.demand(&g, again.ticks() - 1, [1]).unwrap();
    assert_eq!(again.spent().physical.operations, 0);
}
/// Two sessions share their results. One replaces them and saves, then the
/// other, which still holds them, saves.
#[test]
fn what_a_saved_session_holds_is_in_use() {
    // A correction of the first tick replaces all of them, one of the last few.
    for (tick, kept) in [(0, 0), (2, 2 * NODES as usize)] {
        let mut store = Store::new();
        let tip = graph(&mut store);
        let g = Graph::open(&store, tip).unwrap();
        let file = File::new();
        let archive = file.open(ROOMY);
        archive.save(NAME, &observed(&g, [1, 2, 3])).unwrap();
        archive.save(OTHER, &observed(&g, [1, 2, 3])).unwrap();
        drop(archive);

        let archive = file.open(ROOMY);
        let mut one = resume(&archive, &store);
        one.settle(&g).unwrap();
        let resumed = archive.resume(OTHER, Sums, &store, LIMITS);
        let mut other = resumed.unwrap().unwrap();
        other.settle(&g).unwrap();
        other.intervene(&g, tick, 1, Some(99)).unwrap();
        archive.save(OTHER, &other).unwrap();
        let still = in_use(&file, &one).into_iter().filter(|used| *used);
        assert_eq!(still.count(), kept);
        archive.save(NAME, &one).unwrap();
        assert!(!in_use(&file, &one).contains(&false));
    }
}
/// As many results of others were replaced as this session found, so which of its
/// own are among them is not asked.
#[test]
fn results_replaced_by_many_others_do_not_hide_its_own() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let archive = file.open(ROOMY);
    let mut third = observed(&g, [7, 8, 9]);
    archive.save("third", &third).unwrap();
    archive.save(NAME, &observed(&g, [1, 2, 3])).unwrap();
    let mut other = observed(&g, [1, 2, 3]);
    archive.save(OTHER, &other).unwrap();
    let mut one = resume(&archive, &store);
    one.settle(&g).unwrap();
    third.intervene(&g, 0, 1, Some(99)).unwrap();
    archive.save("third", &third).unwrap();
    other.intervene(&g, 0, 1, Some(98)).unwrap();
    archive.save(OTHER, &other).unwrap();
    assert!(in_use(&file, &one).contains(&false));
    archive.save(NAME, &one).unwrap();
    assert!(!in_use(&file, &one).contains(&false));
}
#[test]
fn what_ceased_and_was_read_back_before_the_next_save_is_in_use() {
    const FORGETFUL: Options = Options {
        remembered: 0,
        ..LIMITS
    };
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY)
        .save(NAME, &observed(&g, [1, 2, 3]))
        .unwrap();

    let archive = file.open(ROOMY);
    let resumed = archive.resume(NAME, Sums, &store, FORGETFUL);
    let mut s = resumed.unwrap().unwrap();
    s.settle(&g).unwrap();
    archive.save(NAME, &s).unwrap();
    s.intervene(&g, 0, 1, Some(99)).unwrap();
    s.intervene(&g, 0, 1, None).unwrap();
    archive.save(NAME, &s).unwrap();
    assert!(!in_use(&file, &s).contains(&false));
}
/// Being in one archive says nothing about another.
#[test]
fn what_was_read_from_one_archive_is_saved_in_another() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (one, two) = (File::new(), File::new());
    one.open(ROOMY)
        .save(NAME, &observed(&g, [1, 2, 3]))
        .unwrap();

    let (from, to) = (one.open(ROOMY), two.open(ROOMY));
    let mut s = resume(&from, &store);
    s.demand(&g, 0, [1]).unwrap();
    to.save(NAME, &s).unwrap();
    // The rest is read only now, when the other file is the one saved to.
    s.settle(&g).unwrap();
    to.save(NAME, &s).unwrap();
    assert_eq!(reruns(&two, &store, &g, ROOMY), 0);
    // Another name there shares all of it.
    let shared = two.causes();
    to.save(OTHER, &s).unwrap();
    assert_eq!(two.causes(), shared);
}

const MANY: Options = Options {
    operations: 1 << 20,
    ..LIMITS
};
/// Counts ticks, and adds an occurrence at each.
struct Growing;
const LATER: &str = "LATER";
const NEW: Id = 10;
impl Operations for Growing {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == LATER).into()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(1 + call.inputs.iter().filter_map(|i| i.value()).sum::<u64>())
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
fn reads(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    }
}
impl Evolve for Growing {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, tick: &u64) -> Vec<Edit> {
        let id = NEW + tick;
        let mut edits = vec![
            Edit::PutNode(id, Body::new("Count", 1, &[]).unwrap()),
            Edit::SetRow(id, vec![reads(id, 1, "READS")]),
        ];
        // One in three goes again later.
        if tick.is_multiple_of(3) {
            edits.push(Edit::SetRow(id - 2, vec![]));
            edits.push(Edit::RemoveNode(id - 2));
        }
        edits
    }
}
/// Uses read while learning for so many ticks, and when resuming after that.
/// Compares all of it with what was saved.
fn learned_and_resumed(ticks: u64) -> (u64, u64) {
    let mut store = Store::new();
    let first = [
        Edit::PutNode(1, Body::new("Count", 1, &[]).unwrap()),
        Edit::SetRow(1, vec![reads(1, 1, LATER)]),
    ];
    let first = commit(&store, &[], &first).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut before = Evolution::new(Growing, &graph, MANY).unwrap();
    let mut learned = 0;
    for _ in 0..ticks {
        before.observe(&mut store, []).unwrap();
        learned += before.session().spent().physical.reads;
    }
    let file = File::new();
    file.open(ROOMY).save_evolution(NAME, &before).unwrap();

    let after = file
        .open(ROOMY)
        .resume_evolution(NAME, Growing, &mut store, MANY);
    let (mut after, _) = after.unwrap().unwrap();
    let reads = after.session().spent().physical.reads;
    after.settle(&store).unwrap();
    let (before, after) = (before.session(), after.session());
    assert_eq!(before.revision(), after.revision());
    for tick in 0..ticks {
        assert_eq!(before.revision_at(tick), after.revision_at(tick));
        for id in 1..=NEW + ticks {
            assert_eq!(before.value(tick, id), after.value(tick, id));
            assert_eq!(before.provenance(tick, id), after.provenance(tick, id));
        }
    }
    (learned, reads)
}
#[test]
fn deriving_a_learned_graph_again_reads_what_its_tick_changed() {
    // Learning also looks at everyone who reads what a tick changed. Comparing
    // each graph with the first one, and not the last, would take 72,155 reads.
    let (learned, resumed) = learned_and_resumed(300);
    assert!(
        3 * resumed <= learned,
        "{resumed} reads, {learned} at first"
    );
}
/// The number of its operation is what the first occurrence observes. One adds an
/// occurrence that reads nothing, and two removes it.
struct Switching;
impl Operations for Switching {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [4; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
impl Evolve for Switching {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        match value {
            1 => vec![Edit::PutNode(NEW, Body::new("Given", 1, &[]).unwrap())],
            2 => vec![Edit::RemoveNode(NEW)],
            _ => vec![],
        }
    }
}
/// The last tick removed an occurrence from the graph of the tick to come. After
/// a restart that is taken back, so the next tick has it and must compute it.
#[test]
fn what_was_removed_for_the_next_tick_can_come_back_after_a_restart() {
    let mut store = Store::new();
    let first = [Edit::PutNode(1, Body::new("Given", 1, &[]).unwrap())];
    let first = commit(&store, &[], &first).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut before = Evolution::new(Switching, &graph, ON_DEMAND).unwrap();
    for value in [1, 0, 2] {
        before.observe(&mut store, [(1, value)]).unwrap();
    }
    let file = File::new();
    file.open(ROOMY).save_evolution(NAME, &before).unwrap();

    let archive = file.open(ROOMY);
    let resumed = archive.resume_evolution(NAME, Switching, &mut store, ON_DEMAND);
    let (mut after, _) = resumed.unwrap().unwrap();
    after.intervene(&mut store, 2, 1, Some(0)).unwrap();
    after.observe(&mut store, []).unwrap();
    after.demand(&store, 3, [NEW]).unwrap();
    assert_eq!(after.session().value(3, NEW), Some(&0));
}

// ---- When something was used ----

fn uses(file: &File) -> Vec<(Value, i64)> {
    let rows = file.rows("SELECT cause,used FROM compute_result");
    let used = |v: &Value| match v {
        Value::Integer(n) => *n,
        _ => unreachable!(),
    };
    rows.iter().map(|r| (r[0].clone(), used(&r[1]))).collect()
}
/// The first two saves after reading back find room, and only later ones do not.
#[test]
fn what_was_read_back_two_saves_ago_is_still_known() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, 0..12)).unwrap();
    // Eight bytes for each result, and a tick on demand adds one.
    let room = file.open(ROOMY).held().unwrap() + 2 * 8;
    let archive = file.open(room);
    let resumed = archive.resume(NAME, Sums, &store, ON_DEMAND);
    let mut session = resumed.unwrap().unwrap();
    session.demand(&g, session.ticks() - 1, [1]).unwrap();
    for value in 100..112 {
        session.observe(&g, [(1, value)]).unwrap();
        session.demand(&g, session.ticks() - 1, [1]).unwrap();
        archive.save(NAME, &session).unwrap();
    }
    let resumed = file.open(room).resume(NAME, Sums, &store, ON_DEMAND);
    let mut again = resumed.unwrap().unwrap();
    again.demand(&g, again.ticks() - 1, [1]).unwrap();
    assert_eq!(again.spent().physical.operations, 0);
}
/// It is replaced in the file, like anything else that ceased to hold.
#[test]
fn what_ceased_after_it_was_read_back_goes_first() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY)
        .save(NAME, &observed(&g, [1, 2, 3]))
        .unwrap();
    let archive = file.open(ROOMY);
    let mut session = resume(&archive, &store);
    session.settle(&g).unwrap();
    let first = live(&session);
    session.intervene(&g, 0, 1, Some(99)).unwrap();
    archive.save(NAME, &session).unwrap();
    let is_replaced = |(cause, used): &(Value, i64)| !first.contains(cause) || *used == 0;
    assert!(uses(&file).iter().all(is_replaced));
}
#[test]
fn telling_a_file_of_a_use_takes_back_no_later_one() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, 0..12)).unwrap();
    let room = file.open(ROOMY).held().unwrap() + 6 * 8;
    let archive = file.open(room);
    let mut session = resume(&archive, &store);
    session.settle(&g).unwrap();
    archive.save(NAME, &session).unwrap();
    // Something new, so that the next save is later than the one above.
    archive.save("third", &observed(&g, [500])).unwrap();
    archive.save(OTHER, &observed(&g, 0..12)).unwrap();
    let before = uses(&file);
    session.observe(&g, [(1, 100)]).unwrap();
    archive.save(NAME, &session).unwrap();
    let after = uses(&file);
    assert_eq!(archive.held().unwrap(), room);
    assert!(after.len() < before.len() + 4, "nothing had to go");
    let is_lowered = |(cause, was): &&(Value, i64)| {
        let mut now = after.iter().filter(|(c, _)| c == cause);
        now.any(|(_, now)| now < was)
    };
    assert_eq!(before.iter().filter(is_lowered).count(), 0);
}
/// It counts as used when it was read back, not when the file is told of it.
#[test]
fn what_was_read_back_is_not_newer_than_what_was_written_since() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, 0..12)).unwrap();
    let full = file.open(ROOMY).held().unwrap();
    let archive = file.open(full + 5 * 8);
    let mut session = resume(&archive, &store);
    session.settle(&g).unwrap();
    let read_back = live(&session);
    archive.save(NAME, &session).unwrap();
    session.observe(&g, [(1, 100)]).unwrap();
    archive.save(NAME, &session).unwrap();
    assert_eq!(archive.held().unwrap(), full + 4 * 8, "this one had room");
    session.observe(&g, [(1, 101)]).unwrap();
    archive.save(NAME, &session).unwrap();
    let (old, new): (Vec<_>, Vec<_>) = uses(&file)
        .into_iter()
        .partition(|(cause, _)| read_back.contains(cause));
    let latest = old.iter().map(|(_, used)| used).max().unwrap();
    let earliest = new.iter().map(|(_, used)| used).min().unwrap();
    assert!(latest <= earliest);
}
/// A session names the commit that it follows, so that one is published first.
/// Whoever stops in between finds a head that the saved session can move to.
#[test]
fn a_session_is_saved_after_the_commit_that_it_follows() {
    let mut store = Store::new();
    let first = graph(&mut store);
    let behind = observed(&Graph::open(&store, first).unwrap(), [1, 2, 3]);
    let next = commit(&store, &[first], &[Edit::RemoveEdge(1)]).unwrap();
    let next = next.admit(&mut store).unwrap();
    let head = Graph::open(&store, next).unwrap();
    let mut ahead = observed(&Graph::open(&store, first).unwrap(), [1, 2, 3]);
    ahead.revise(&head).unwrap();
    let file = File::new();

    // Published and then stopped: the session is where it was, and moves on.
    file.open(ROOMY).save(NAME, &behind).unwrap();
    let mut s = resume(&file.open(ROOMY), &store);
    assert_eq!(s.revision(), first);
    s.revise(&head).unwrap();
    s.settle(&head).unwrap();
    assert_eq!(live(&s), live(&ahead));

    // Saved and then stopped: nobody has the commit that it names.
    file.open(ROOMY).save(NAME, &ahead).unwrap();
    let mut unpublished = Store::new();
    assert_eq!(graph(&mut unpublished), first);
    let lost = file.open(ROOMY).resume(NAME, Sums, &unpublished, LIMITS);
    let lost = lost.err().unwrap();
    let is_missing = matches!(&lost, Unresumed::Archive(Failure::Graph(Error::Missing)));
    assert!(is_missing, "{lost:?}");
    assert_eq!(resume(&file.open(ROOMY), &store).revision(), next);
}
