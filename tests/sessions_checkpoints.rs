#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Checkpoints of a session in a repository: going on from them, and what happens
//! to every saved result once a receipt found a difference.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "stored/seal.rs"]
mod seal;

use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    Error, Pin,
};
use learning::{base, LIMITS};
use logged::{seen, Bits, Pupil, Seen, CALLS, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc, Mutex, MutexGuard,
};

const NAME: &str = "main";
const OTHER: &str = "other";
const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;
const VALUES: [f64; 4] = [1.0, 0.5, 0.375, 0.25];
const RESULTS: &str = "SELECT count(*) FROM knotrail_result";
const PLACED: &str = "SELECT count(*) FROM knotrail_placed";
/// Results that differ from the right ones although their causes are the same.
const WRONG: u64 = 1;

/// Calls are counted for the whole process.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
    first: Pin,
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let first = first.pin();
        Self {
            scratch,
            repo,
            store,
            sessions,
            first,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.first).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    fn run(&self, sql: &str) {
        self.db().execute_batch(sql).unwrap();
    }
    fn count(&self, sql: &str) -> i64 {
        self.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn audit(&self, name: &str) -> Result<Serving, Failed> {
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &self.repo.lineage(), name)
    }
    /// A session that was told all values, settled.
    fn session(&self, drift: u64, options: Options) -> Session<Pupil> {
        let graph = self.graph();
        let mut session = Session::new(drifting(drift), &graph, options).unwrap();
        for value in VALUES {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            session.observe(&graph, values).unwrap();
        }
        session.settle(&graph).unwrap();
        session
    }
    fn evolution(&mut self, drift: u64) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let mut evolution = Evolution::new(drifting(drift), &graph, LIMITS).unwrap();
        for value in VALUES {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            evolution.observe(&mut self.store, values).unwrap();
        }
        evolution.settle(&self.store).unwrap();
        evolution
    }
    fn save(&mut self, name: &str, session: &mut Session<Pupil>) {
        self.sessions.save(&mut self.repo, name, session).unwrap();
    }
    /// Nobody can vouch for the results that are there. So the save is refused, which the file
    /// said before, and the same session is saved once somebody dropped them.
    fn save_or_forget(&mut self, name: &str, session: &mut Session<Pupil>, refused: &mut u32) {
        let before = *refused;
        let is_suspect = Repository::has_suspect_results(&self.scratch.0.join("graph")).unwrap();
        match self.sessions.save(&mut self.repo, name, session) {
            Err(Failed::Suspect) => {
                *refused += 1;
                self.sessions.forget_results(&mut self.repo).unwrap();
                self.save(name, session);
            }
            done => done.unwrap(),
        }
        assert_eq!(*refused > before, is_suspect);
    }
    fn open(&self, name: &str) -> Session<Pupil> {
        let (ops, store) = (drifting(0), &self.store);
        let opened = self.sessions.open(&self.repo, name, ops, store, LIMITS);
        opened.unwrap().unwrap()
    }
    fn open_evolution(&mut self) -> Evolution<Pupil> {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (ops, store) = (drifting(0), &mut self.store);
        let opened = self
            .sessions
            .open_evolution(&self.repo, NAME, ops, store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// Save a checkpoint of a session and verify it with honest operations.
    fn mark(&mut self, session: &mut Session<Pupil>) -> Receipt {
        self.save(NAME, session);
        let checkpoint = session.checkpoint(&self.graph(), &Bits).unwrap();
        self.sessions
            .save_checkpoint(&mut self.repo, NAME, session, &checkpoint)
            .unwrap();
        let log = self.sessions.log(&self.repo, NAME).unwrap().unwrap();
        let entry = log.last_entry();
        log.verify_session(entry, drifting(0), &Bits, &self.store, LIMITS, FREE)
            .unwrap()
    }
    fn mark_evolution(&mut self, evolution: &mut Evolution<Pupil>) -> Receipt {
        let sessions = self.sessions.clone();
        sessions
            .save_evolution(&mut self.repo, NAME, evolution)
            .unwrap();
        let checkpoint = evolution.checkpoint(&self.store, &Bits).unwrap();
        sessions
            .save_evolution_checkpoint(&mut self.repo, NAME, evolution, &checkpoint)
            .unwrap();
        let log = sessions.log(&self.repo, NAME).unwrap().unwrap();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let entry = log.last_entry();
        log.verify_evolution(entry, drifting(0), &Bits, &mut store, LIMITS, FREE)
            .unwrap()
    }
}
trait LastEntry {
    fn last_entry(&self) -> u64;
}
impl LastEntry for Log {
    fn last_entry(&self) -> u64 {
        self.entries().last().unwrap().number()
    }
}
fn drifting(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
/// Operations are honest from now on.
fn mend(session: &Session<Pupil>) {
    session.operations().drift.store(0, Relaxed);
}
fn calls<T>(work: impl FnOnce() -> T) -> (u64, T) {
    let before = CALLS.load(Relaxed);
    let done = work();
    (CALLS.load(Relaxed) - before, done)
}
fn settled(session: &mut Session<Pupil>, graph: &Graph<'_>) -> Seen {
    session.settle(graph).unwrap();
    for (tick, id) in (0..session.ticks()).flat_map(|t| (1..=8).map(move |id| (t, id))) {
        if session.status(tick, id) == Some(Status::Lost) {
            session.demand(graph, tick, [id]).unwrap();
        }
    }
    seen(session)
}
/// Without any row of a result, opening takes over what the checkpoint has. The
/// next tick then needs nothing from before it.
#[test]
fn opening_without_rows_goes_on_from_the_checkpoint() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(0, LIMITS);
    let receipt = desk.mark(&mut one);
    assert_eq!(receipt.finding, None);
    assert_eq!(one.admit(&receipt), Ok(true));
    desk.save(NAME, &mut one);
    let serving = desk.audit(NAME).unwrap();
    assert_eq!(serving.goes_on_from, Some(receipt.entry));
    let whole = desk.open(NAME);
    assert_eq!(whole.checkpoints(), one.checkpoints());

    desk.sessions.forget_results(&mut desk.repo).unwrap();
    let next = [(PROMPT, 2.0), (WAITS, 1.0)];
    let graph = desk.graph();
    one.observe(&graph, next).unwrap();
    let mut left = desk.open(NAME);
    assert_eq!(left.status(0, PROMPT), Some(Status::Lost));
    assert!(left.status(3, PROMPT).is_some_and(|s| s != Status::Lost));
    let (with, _) = calls(|| left.observe(&graph, next).unwrap());
    assert_eq!(left.spent().restoring, Default::default());
    assert!(settled(&mut left, &graph) == seen(&one));

    desk.run("DELETE FROM knotrail_checkpoint");
    let mut bare = desk.open(NAME);
    let (without, _) = calls(|| bare.observe(&graph, next).unwrap());
    assert!(with < without, "{with} {without}");
    assert!(settled(&mut bare, &graph) == seen(&one));
}
/// The receipt of a checkpoint that was saved earlier is admitted after opening,
/// and the next checkpoint builds on that one. A change before it still voids it.
#[test]
fn an_opened_session_knows_where_its_checkpoints_stand() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(0, LIMITS);
    let receipt = desk.mark(&mut one);
    let mut opened = desk.open(NAME);
    assert_eq!(opened.checkpoints(), one.checkpoints());
    assert_eq!(opened.checkpoints().len(), 1);
    assert_eq!(opened.admit(&receipt), Ok(true));
    desk.save(NAME, &mut opened);

    let mut opened = desk.open(NAME);
    assert!(opened.checkpoints()[0].has_authority());
    let graph = desk.graph();
    opened.observe(&graph, [(PROMPT, 2.0)]).unwrap();
    let next = desk.mark(&mut opened);
    assert_eq!((next.from, next.finding), (receipt.entry, None));
    // It has only the commits since the first one, so without that it is of no use.
    assert_eq!(opened.admit(&next), Ok(true));
    desk.save(NAME, &mut opened);
    desk.run("DELETE FROM knotrail_checkpoint WHERE number=(SELECT min(number) FROM knotrail_checkpoint)");
    let serving = desk.audit(NAME).unwrap();
    assert_eq!(
        (serving.lost, serving.stranded),
        (vec![receipt.entry], vec![next.entry])
    );

    let mut opened = desk.open(NAME);
    let graph = desk.graph();
    opened.intervene(&graph, 0, PROMPT, Some(0.75)).unwrap();
    assert!(opened.checkpoints().iter().all(|standing| standing.is_void));
}
/// A value that a codec reads as another one is not taken over, though the digest
/// of its bytes is right.
struct Shifted;
impl Codec for Shifted {
    type Value = f64;
    fn version(&self) -> Pin {
        Bits.version()
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        Bits.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Bits.decode(bytes).map(|value| value + 1.0)
    }
}
#[test]
fn a_row_that_reads_as_another_value_is_damaged() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(0, LIMITS);
    desk.save(NAME, &mut one);
    let sessions = Arc::new(Sessions::of(&mut desk.repo, Shifted, ROOMY).unwrap());
    let opened = sessions.open(&desk.repo, NAME, drifting(0), &desk.store, LIMITS);
    let opened = opened.unwrap().unwrap();
    assert!(sessions.rejected() > 0);
    let values = (1..=8).filter_map(|id| opened.value(3, id));
    assert_eq!(values.count(), 0);
    _ = desk.open(NAME);
    assert_eq!(desk.sessions.rejected(), 0);
}
/// Whatever is wrong with a result, its cause is that of the right one. So nothing
/// that was computed before may come back by its cause: not from the memory of this
/// session, not from the repository and not from another session there.
#[test]
fn nothing_computed_before_a_refutation_is_used_after_it() {
    let _alone = alone();
    for remembered in [0, 100] {
        let options = Options {
            remembered,
            ..LIMITS
        };
        let mut desk = Desk::new();
        let right = seen(&desk.session(0, LIMITS));
        // Another session has the same causes, and shares the results.
        let mut running = desk.session(WRONG, options.clone());
        desk.save(OTHER, &mut running);
        let mut one = desk.session(WRONG, options);
        let receipt = desk.mark(&mut one);
        assert!(receipt.finding.is_some());
        [&one, &running].into_iter().for_each(mend);
        assert!(desk.count(RESULTS) > 0);

        // Until it is saved, only this session knows.
        assert_eq!(one.admit(&receipt), Ok(true));
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        assert!(settled(&mut one, &graph) == right, "running, {remembered}");
        desk.sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
        assert!(seen(&desk.open(NAME)) == right, "opened, {remembered}");
        assert!(desk.audit(NAME).unwrap().goes_on_from.is_none());

        // The other one had results in the file. Now it has none there.
        let mut opened = desk.open(OTHER);
        assert!(settled(&mut opened, &graph) == right, "other, {remembered}");
        // The one that runs still has them, and its save gives them up.
        assert!(seen(&running) != right);
        running.observe(&graph, []).unwrap();
        desk.sessions
            .save(&mut desk.repo, OTHER, &mut running)
            .unwrap();
        assert!(settled(&mut running, &graph) == settled(&mut opened_with(&desk), &graph));
        desk.sessions
            .save(&mut desk.repo, OTHER, &mut running)
            .unwrap();
        let mut fresh = desk.session(0, LIMITS);
        fresh.observe(&graph, []).unwrap();
        assert!(seen(&desk.open(OTHER)) == seen(&fresh), "{remembered}");
        assert!(desk.audit(OTHER).is_ok() && desk.audit(NAME).is_ok());
    }
}
fn opened_with(desk: &Desk) -> Session<Pupil> {
    desk.open(OTHER)
}
/// The same for a session that was opened, which can look into the repository, and
/// for results that were superseded before the checkpoint and are remembered.
#[test]
fn nothing_remembered_or_recalled_from_before_a_refutation_comes_back() {
    let _alone = alone();
    let options = Options {
        remembered: 1 << 20,
        ..LIMITS
    };
    let mut desk = Desk::new();
    let right = seen(&desk.session(0, LIMITS));
    let mut one = desk.session(WRONG, options);
    // What this supersedes is remembered.
    one.intervene(&desk.graph(), 0, PROMPT, Some(3.0)).unwrap();
    one.settle(&desk.graph()).unwrap();
    let receipt = desk.mark(&mut one);
    assert!(receipt.finding.is_some());
    mend(&one);

    let mut opened = desk.open(NAME);
    assert_eq!(opened.admit(&receipt), Ok(true));
    assert_eq!(one.admit(&receipt), Ok(true));
    let graph = desk.graph();
    for session in [&mut opened, &mut one] {
        session.settle(&graph).unwrap();
        session.intervene(&graph, 0, PROMPT, None).unwrap();
        assert!(settled(session, &graph) == right);
    }
}
/// The entry with the receipt and the end of all results are one transaction.
#[test]
fn a_refutation_is_saved_with_the_end_of_all_results_or_not_at_all() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = seen(&desk.session(0, LIMITS));
    let mut one = desk.session(WRONG, LIMITS);
    let receipt = desk.mark(&mut one);
    mend(&one);
    assert_eq!(one.admit(&receipt), Ok(true));
    let before = (desk.count(RESULTS), desk.count(PLACED));
    let entries = "SELECT count(*) FROM knotrail_log";
    let logged = desk.count(entries);
    for table in ["knotrail_result", "knotrail_placed", "knotrail_derived"] {
        desk.run(&format!(
            "CREATE TRIGGER stop BEFORE DELETE ON {table}
             BEGIN SELECT RAISE(ABORT, 'stopped'); END"
        ));
        let stopped = desk.sessions.save(&mut desk.repo, NAME, &mut one);
        desk.run("DROP TRIGGER stop");
        if stopped.is_ok() {
            panic!("{table} is not dropped");
        }
        assert_eq!((desk.count(RESULTS), desk.count(PLACED)), before);
        assert_eq!(desk.count(entries), logged);
    }
    desk.save(NAME, &mut one);
    assert_eq!((desk.count(RESULTS), desk.count(PLACED)), (0, 0));
    assert_eq!(desk.count(entries), logged + 1);
    let mut opened = desk.open(NAME);
    assert!(settled(&mut opened, &desk.graph()) == right);
}
/// The graphs of an evolution were learned from the results that were wrong. Nothing can
/// be changed until all of them were learned again.
#[test]
fn an_evolution_learns_again_after_a_refutation() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = {
        let mut other = Desk::new();
        let honest = other.evolution(0);
        seen(honest.session())
    };
    // Its graphs were learned before anything was wrong. Another commit would be no
    // finding, but a refusal.
    let mut one = desk.evolution(0);
    one.release(&desk.store, 3).unwrap();
    one.session().operations().drift.store(WRONG, Relaxed);
    one.settle(&desk.store).unwrap();
    let receipt = desk.mark_evolution(&mut one);
    assert!(receipt.finding.is_some());
    mend(one.session());
    assert_eq!(one.admit(&receipt), Ok(true));
    let first = desk.first;
    let refused = one.rebase(&mut desk.store, first).unwrap_err();
    assert_eq!(refused, Refusal::Doubtful);
    assert!(one.learn_again(&mut desk.store).unwrap().is_complete());
    let sessions = desk.sessions.clone();
    for _ in 0..2 {
        sessions
            .save_evolution(&mut desk.repo, NAME, &mut one)
            .unwrap();
        assert_eq!(one.trust(), Trust::Unquestioned);
        one.settle(&desk.store).unwrap();
        assert!(seen(one.session()) == right);
    }
    assert!(seen(desk.open_evolution().session()) == right);
}
/// If a row of a tick is damaged, graphs are learned again only since the last
/// checkpoint that counts.
#[test]
fn an_evolution_without_the_rows_of_its_ticks_starts_from_the_checkpoint() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.evolution(0);
    let receipt = desk.mark_evolution(&mut one);
    assert_eq!(receipt.finding, None);
    assert_eq!(one.admit(&receipt), Ok(true));
    one.observe(&mut desk.store, [(PROMPT, 2.0), (WAITS, 1.0)])
        .unwrap();
    one.settle(&desk.store).unwrap();
    let sessions = desk.sessions.clone();
    sessions
        .save_evolution(&mut desk.repo, NAME, &mut one)
        .unwrap();
    let right = seen(one.session());
    let lost = "DELETE FROM knotrail_tick WHERE tick=1; DELETE FROM knotrail_placed;
        DELETE FROM knotrail_result";
    let mut asked = vec![];
    for also in ["", "DELETE FROM knotrail_checkpoint"] {
        desk.run(lost);
        desk.run(also);
        let (count, mut opened) = calls(|| desk.open_evolution());
        asked.push(count);
        opened.settle(&desk.store).unwrap();
        let commits = |e: &Evolution<Pupil>| -> Vec<Option<Pin>> {
            (0..5).map(|tick| e.session().revision_at(tick)).collect()
        };
        assert!(commits(&opened) == commits(&one));
        for (tick, id) in (0..5).flat_map(|t| (0..=110).map(move |id| (t, id))) {
            if opened.session().status(tick, id) == Some(Status::Lost) {
                match opened.demand(&desk.store, tick, [id]) {
                    Ok(_) => {}
                    // One that this graph does not have.
                    Err(Refusal::Absent(_)) => {}
                    other => _ = other.unwrap(),
                }
            }
        }
        seen(opened.session()).assert_part_of(&right, &|| also.into());
    }
    assert!(asked[0] < asked[1], "{asked:?}");
}
/// A second save of the same session is refused, and says so.
#[test]
fn a_checkpoint_of_another_session_is_not_kept() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(0, LIMITS);
    let mut other = desk.session(0, LIMITS);
    desk.save(NAME, &mut one);
    desk.save(OTHER, &mut other);
    let checkpoint = one.checkpoint(&desk.graph(), &Bits).unwrap();
    let kept = desk
        .sessions
        .save_checkpoint(&mut desk.repo, OTHER, &mut other, &checkpoint);
    let kept = format!("{:?}", kept.unwrap_err());
    assert!(kept.contains(&format!("{:?}", Error::Missing)), "{kept}");
    assert_eq!(desk.count("SELECT count(*) FROM knotrail_checkpoint"), 0);
}
/// The number of refuted checkpoints is in the row of the session, and the log says
/// it too. A row with another number is refused, although its digest and the sum over
/// the list of sessions are right.
#[test]
fn the_audit_counts_the_receipts_that_found_a_difference() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(WRONG, LIMITS);
    let receipt = desk.mark(&mut one);
    assert_eq!(one.admit(&receipt), Ok(true));
    desk.save(NAME, &mut one);
    assert!(desk.audit(NAME).is_ok());
    let db = desk.db();
    let content = "SELECT content FROM knotrail_session";
    let mut content: Vec<u8> = db.query_row(content, [], |r| r.get(0)).unwrap();
    // Behind it are only the byte of an index that is not there and the sum.
    let at = content.len() - 32 - 1 - 8;
    assert_eq!(content[at..at + 8], 1u64.to_le_bytes());
    content[at] = 0;
    let name = NAME.as_bytes();
    let sealed = [
        &b"knotrail.session.4"[..],
        &(name.len() as u64).to_le_bytes(),
        name,
        &content,
    ];
    let digest = knotrail::pin(&sealed.concat());
    let set = "UPDATE knotrail_session SET content=?1, digest=?2";
    db.execute(set, (content, digest)).unwrap();
    seal::seal(&db);
    assert!(matches!(desk.audit(NAME), Err(Failed::Session)));
}
/// The commit of every tick and of the one to come.
fn commits(evolution: &Evolution<Pupil>) -> Vec<Option<Pin>> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick));
    ticks.chain([Some(session.revision())]).collect()
}
/// An evolution learned from wrong results, and only the checkpoint of another one
/// shows that such results were there. Learning again mends it, with a correction at the
/// first tick, whichever occurrence that is at. That holds too if it ran on and was saved
/// after the other one had found the difference. A correction of something that the right
/// graph does not have is reported, and then nothing is replaced.
#[test]
fn a_correction_mends_what_was_learned_before_another_session_was_refuted() {
    let _alone = alone();
    for (node, runs_on) in (1..=8).flat_map(|node| [(node, false), (node, true)]) {
        let mut desk = Desk::new();
        let sessions = desk.sessions.clone();
        let mut misled = desk.evolution(WRONG);
        sessions
            .save_evolution(&mut desk.repo, OTHER, &mut misled)
            .unwrap();

        // The graphs of this one are right, and its results are not.
        let mut one = desk.evolution(0);
        one.release(&desk.store, 3).unwrap();
        one.session().operations().drift.store(WRONG, Relaxed);
        one.settle(&desk.store).unwrap();
        let receipt = desk.mark_evolution(&mut one);
        assert!(receipt.finding.is_some());
        [&one, &misled].into_iter().for_each(|e| mend(e.session()));
        assert_eq!(one.admit(&receipt), Ok(true));
        sessions
            .save_evolution(&mut desk.repo, NAME, &mut one)
            .unwrap();

        let mut right = desk.evolution(0);
        if runs_on {
            right.observe(&mut desk.store, []).unwrap();
            misled.observe(&mut desk.store, []).unwrap();
            sessions
                .save_evolution(&mut desk.repo, OTHER, &mut misled)
                .unwrap();
            // Its own save has told it.
            let refused = misled.observe(&mut desk.store, []).unwrap_err();
            assert_eq!(refused, Refusal::Doubtful);
        }
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let opened = sessions.open_evolution(&desk.repo, OTHER, drifting(0), &mut store, LIMITS);
        let mut opened = opened.unwrap().unwrap();
        assert!(commits(&opened) != commits(&right), "nothing to mend");
        assert_eq!(opened.trust(), Trust::Doubtful);
        let changed = right.intervene(&mut desk.store, 0, node, Some(0.75));
        let doubted = if runs_on { &mut misled } else { &mut opened };
        let before = commits(doubted);
        let amend = [(0, node, Amend::Replace(Some(0.75)))];
        doubted.begin_again(&store, None, amend).unwrap();
        let relearned = doubted.learn_again(&mut store).unwrap();
        assert_eq!(
            relearned.is_complete(),
            changed.is_ok(),
            "{node}, {runs_on}"
        );
        sessions
            .save_evolution(&mut desk.repo, OTHER, doubted)
            .unwrap();
        if changed.is_ok() {
            assert!(commits(doubted) == commits(&right), "{node}, {runs_on}");
            assert_eq!(doubted.trust(), Trust::Unquestioned);
        } else {
            let [one] = &relearned.misplaced[..] else {
                panic!("{:?}", relearned.misplaced);
            };
            assert_eq!((one.tick, one.node), (0, node));
            assert_eq!(one.supply, Supply::Replacement);
            assert!(commits(doubted) == before);
            assert_ne!(doubted.trust(), Trust::Unquestioned);
        }
    }
}
/// Whoever verifies honestly what was learned from wrong results gets other graphs. That
/// is a finding which can be saved, and not only a refusal. It also is if the log then
/// says something of an occurrence that only the wrong graph has.
#[test]
fn graphs_that_were_learned_wrongly_are_a_finding() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut wrong = desk.evolution(WRONG);
    let right = desk.evolution(0);
    let differs = |tick| {
        let [is, was] = [&wrong, &right].map(|e| e.session().revision_at(tick));
        is != was
    };
    let first = (0..4)
        .find(|tick| differs(*tick))
        .expect("they learned the same");
    let receipt = desk.mark_evolution(&mut wrong);
    let Some(Finding::OtherCommit { tick, held, made }) = receipt.finding else {
        panic!("{:?}", receipt.finding);
    };
    assert_eq!(tick, first);
    assert_eq!(Some(held), wrong.session().revision_at(first));
    assert_eq!(Some(made), right.session().revision_at(first));
    assert_eq!(wrong.admit(&receipt), Ok(true));
    let sessions = desk.sessions.clone();
    sessions
        .save_evolution(&mut desk.repo, NAME, &mut wrong)
        .unwrap();
    let row = desk.sessions.look(&desk.repo, NAME).unwrap().unwrap();
    assert_eq!(row.refuted, 1);

    // Once it learned everything again, what it was before refutes nothing.
    mend(wrong.session());
    assert!(wrong.learn_again(&mut desk.store).unwrap().is_complete());
    sessions
        .save_evolution(&mut desk.repo, NAME, &mut wrong)
        .unwrap();
    wrong.settle(&desk.store).unwrap();
    let receipt = desk.mark_evolution(&mut wrong);
    assert_eq!(receipt.finding, None);
}
/// The refutations in the row of the repository: all behind the sums of the sessions and
/// of the results. None if there is no such row.
fn refutations(desk: &Desk) -> Option<Vec<u8>> {
    let sql = "SELECT content FROM knotrail_doubt WHERE owner=x''";
    let content: Vec<u8> = desk.db().query_row(sql, [], |r| r.get(0)).ok()?;
    Some(content[65..].to_vec())
}
/// The table of doubt only saves time. Whatever happens to it, the next save finds the
/// same refutations in the logs.
#[test]
fn refutations_are_found_again_without_their_table() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut other = desk.session(0, LIMITS);
    desk.save(OTHER, &mut other);
    assert_eq!(refutations(&desk), Some(vec![]));
    let mut session = desk.session(WRONG, LIMITS);
    let receipt = desk.mark(&mut session);
    assert!(receipt.finding.is_some());
    assert!(session.admit(&receipt).unwrap());
    desk.save(NAME, &mut session);
    let known = refutations(&desk).unwrap();
    // One log with one receipt.
    assert_eq!(known.len(), 80);
    let mut refused = 0;
    for harm in [
        "DROP TABLE knotrail_doubt",
        "DELETE FROM knotrail_doubt",
        "UPDATE knotrail_doubt SET digest=zeroblob(32)",
        "UPDATE knotrail_doubt SET content=substr(content,1,65)",
        "UPDATE knotrail_doubt SET content=x''",
    ] {
        desk.run(harm);
        let mut again = desk.open(OTHER);
        let graph = desk.graph();
        again.observe(&graph, [(PROMPT, 0.5)]).unwrap();
        desk.save_or_forget(OTHER, &mut again, &mut refused);
        assert_eq!(refutations(&desk).as_ref(), Some(&known), "{harm}");
    }
    // The refutation dropped all results, so there was none to vouch for at the first one.
    assert_eq!(refused, 4);
}
/// A session that only runs has results of another one. Once somebody finds that one to be
/// wrong, a lookup says so, and from the next call on nothing of it is left.
#[test]
fn a_running_session_gives_up_what_somebody_else_refuted() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut wrong = desk.session(WRONG, LIMITS);
    desk.save(OTHER, &mut wrong);
    let mut running = desk.open(OTHER);
    let mut honest = desk.session(0, LIMITS);
    assert!(seen(&running) != seen(&honest), "nothing to mend");
    // The same results, found to be wrong under another name.
    let mut one = desk.session(WRONG, LIMITS);
    let receipt = desk.mark(&mut one);
    assert!(receipt.finding.is_some());
    assert!(one.admit(&receipt).unwrap());
    desk.save(NAME, &mut one);

    let graph = Graph::open(&desk.store, desk.first).unwrap();
    for value in [0.625, 0.875] {
        for session in [&mut running, &mut honest] {
            session.observe(&graph, [(PROMPT, value)]).unwrap();
        }
    }
    let [running, honest] = [&mut running, &mut honest].map(|s| settled(s, &graph));
    assert!(running == honest);
}
static CAME: AtomicBool = AtomicBool::new(false);
/// Reads as [`Bits`] do, and lets somebody else in at one of its calls.
struct Interrupted {
    left: Mutex<usize>,
    then: Box<dyn Fn() + Send + Sync>,
}
impl Codec for Interrupted {
    type Value = f64;
    fn version(&self) -> Pin {
        Bits.version()
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        Bits.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        let mut left = self.left.lock().unwrap();
        *left = left.wrapping_sub(1);
        if *left == 0 {
            (self.then)();
        }
        Bits.decode(bytes)
    }
}
/// Somebody else changes the file while a session is opened from its checkpoints, at every
/// moment that there is. A checkpoint that is gone or damaged by then costs work. One that
/// cannot be read refuses, and nothing is lost by that.
#[test]
fn a_checkpoint_that_goes_while_it_is_opened_changes_no_answer() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.session(0, LIMITS);
    for value in [0.625, 0.875] {
        let receipt = desk.mark(&mut one);
        assert!(one.admit(&receipt).unwrap());
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        one.observe(&graph, [(PROMPT, value), (WAITS, 1.0)])
            .unwrap();
        one.settle(&graph).unwrap();
    }
    desk.save(NAME, &mut one);
    let right = seen(&one);
    // Only the checkpoints have results now.
    desk.run("DELETE FROM knotrail_placed; DELETE FROM knotrail_result;");
    desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_checkpoint;");
    assert_eq!(desk.count("SELECT count(*) FROM kept"), 2);
    // Two that are whole, of another session that was told other values.
    let mut other = Desk::new();
    let graph = Graph::open(&other.store, other.first).unwrap();
    let mut foreign = Session::new(drifting(0), &graph, LIMITS).unwrap();
    desk.run("CREATE TABLE forged(content BLOB)");
    for round in 0..2 {
        let graph = Graph::open(&other.store, other.first).unwrap();
        for value in VALUES {
            let told = [(PROMPT, value + 1.0), (WAITS, 1.0)];
            foreign.observe(&graph, told).unwrap();
        }
        foreign.settle(&graph).unwrap();
        let receipt = other.mark(&mut foreign);
        assert!(foreign.admit(&receipt).unwrap());
        let last = "SELECT content FROM knotrail_checkpoint ORDER BY number DESC LIMIT 1";
        let content: Vec<u8> = other.db().query_row(last, [], |r| r.get(0)).unwrap();
        let add = "INSERT INTO forged VALUES(?1)";
        assert_eq!(desk.db().execute(add, [content]).unwrap(), 1, "{round}");
    }
    let file = desk.scratch.0.join("graph");
    const BACK: &str = "DELETE FROM knotrail_checkpoint;
         INSERT INTO knotrail_checkpoint SELECT * FROM kept;";
    let harms = [
        ("DELETE FROM knotrail_checkpoint", BACK),
        ("UPDATE knotrail_checkpoint SET content=x'00'", BACK),
        (
            "UPDATE knotrail_checkpoint SET content=(SELECT content FROM forged WHERE rowid=
             (SELECT count(*) FROM kept WHERE kept.number<=knotrail_checkpoint.number))",
            BACK,
        ),
        (
            "ALTER TABLE knotrail_checkpoint RENAME TO gone",
            "ALTER TABLE gone RENAME TO knotrail_checkpoint",
        ),
    ];
    let open = |left: usize, harm: &'static str| {
        let file = file.clone();
        let then = move || {
            CAME.store(true, Relaxed);
            let db = Connection::open(&file).unwrap();
            db.execute_batch(harm).unwrap();
        };
        let codec = Interrupted {
            left: Mutex::new(left),
            then: Box::new(then),
        };
        let mut repo = Repository::open(&desk.scratch.0.join("graph"), Durability::System).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, codec, ROOMY).unwrap());
        let (runs, opened) = calls(|| {
            let opened = sessions.open(&repo, NAME, drifting(0), &store, LIMITS);
            opened.map(|opened| {
                let graph = Graph::open(&store, desk.first).unwrap();
                settled(&mut opened.unwrap(), &graph)
            })
        });
        (runs, opened.map_err(|refused| format!("{refused:?}")))
    };
    let (least, undisturbed) = open(usize::MAX, "");
    assert!(undisturbed.unwrap() == right);
    for (harm, back) in harms {
        let (mut more, mut refused) = (0, 0);
        for left in 1.. {
            let (runs, opened) = open(left, harm);
            let has_come = CAME.swap(false, Relaxed);
            match opened {
                Ok(seen) => assert!(seen == right, "{harm} at {left}"),
                Err(_) => refused += 1,
            }
            more += u64::from(runs > least);
            if !has_come {
                // It was open before that call.
                break;
            }
            desk.run(back);
        }
        println!("{harm}: {more} ran more, {refused} refused");
        match harm.starts_with("ALTER") {
            true => assert!(refused > 0, "{harm}"),
            false => assert!(more > 0 && refused == 0, "{harm}: {more} {refused}"),
        }
        assert!(open(usize::MAX, "").1.unwrap() == right, "{harm}");
    }
}
/// A session that gave everything up when it heard of a refutation names the entry where it
/// did. That one can have observed something. What it computed since is still good after
/// an opening.
#[test]
fn what_was_computed_since_a_refutation_is_there_after_opening() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut running = desk.session(0, LIMITS);
    desk.save(OTHER, &mut running);
    let mut one = desk.session(WRONG, LIMITS);
    let receipt = desk.mark(&mut one);
    assert!(one.admit(&receipt).unwrap() && receipt.finding.is_some());
    desk.save(NAME, &mut one);

    let graph = Graph::open(&desk.store, desk.first).unwrap();
    for value in [0.625, 0.875, 0.125] {
        running.observe(&graph, [(PROMPT, value)]).unwrap();
        running.settle(&graph).unwrap();
        desk.sessions
            .save(&mut desk.repo, OTHER, &mut running)
            .unwrap();
    }
    let right = settled(&mut running, &graph);
    desk.sessions
        .save(&mut desk.repo, OTHER, &mut running)
        .unwrap();
    let mut opened = desk.open(OTHER);
    // Another session shares no result that only this one's rows could find.
    let (runs, again) = calls(|| settled(&mut opened, &graph));
    assert!(again == right);
    assert_eq!(runs, 0);
    let rows = opened.spent().restoring;
    assert_eq!(rows, Work::default());
}

/// The table that remembers what was refuted.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doubt {
    Kept,
    Lost,
    Older,
}
/// Who saves after the tables were put back, before anybody opens a session.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Saver {
    Nobody,
    /// A session that is new here.
    New,
    /// One that was open all the time, and goes on by a tick.
    Running,
}
/// Results that were refuted come back, as tables of an older copy and without anybody making
/// a digest. The rest is newer: it knows the refutation, and an honest session has saved its
/// results since. The table that remembers refutations is there, lost or older too. Somebody
/// saves first or nobody does. Results are found by their rows, or only by their cause.
/// **Whoever opens a session gets the right values.**
#[test]
fn older_tables_do_not_bring_back_what_was_refuted() {
    let _alone = alone();
    let all = ["placed", "result", "derived"];
    let mut wrong = vec![];
    let mut all_cases = 0;
    let mut refused = 0;
    let ways =
        [Doubt::Kept, Doubt::Lost, Doubt::Older].map(|doubt| [(doubt, false), (doubt, true)]);
    let ways = ways.concat();
    for (chosen, (doubt, by_cause)) in (1..8usize).flat_map(|c| ways.iter().map(move |w| (c, *w))) {
        for saver in [Saver::Nobody, Saver::New, Saver::Running] {
            all_cases += 1;
            let tables: Vec<&str> = (0..3)
                .filter(|i| chosen >> i & 1 == 1)
                .map(|i| all[i])
                .collect();
            let mut desk = Desk::new();
            let right = seen(&desk.session(0, LIMITS));
            let mut running = desk.session(WRONG, LIMITS);
            desk.save(OTHER, &mut running);
            let mut one = desk.session(WRONG, LIMITS);
            let receipt = desk.mark(&mut one);
            assert!(receipt.finding.is_some());
            [&one, &running].into_iter().for_each(mend);
            assert_eq!(one.admit(&receipt), Ok(true));
            let copy = desk.scratch.0.join("before").display().to_string();
            desk.run(&format!("VACUUM main INTO '{copy}'"));
            desk.save(NAME, &mut one);
            let mut opened = desk.open(NAME);
            assert!(settled(&mut opened, &desk.graph()) == right);
            desk.save(NAME, &mut opened);

            let db = desk.db();
            db.execute_batch(&format!("ATTACH '{copy}' AS old; BEGIN"))
                .unwrap();
            for table in &tables {
                let put = "DELETE FROM main.knotrail_# ; INSERT INTO main.knotrail_# SELECT * FROM old.knotrail_#";
                db.execute_batch(&put.replace('#', table)).unwrap();
            }
            match doubt {
                Doubt::Kept => {}
                Doubt::Lost => db.execute_batch("DELETE FROM knotrail_doubt").unwrap(),
                Doubt::Older => {
                    let is_there =
                        "SELECT count(*) FROM old.sqlite_schema WHERE name='knotrail_doubt'";
                    let is_there: i64 = db.query_row(is_there, [], |r| r.get(0)).unwrap();
                    assert_eq!(is_there, 1);
                    let put = "DELETE FROM main.knotrail_doubt;
                        INSERT INTO main.knotrail_doubt SELECT * FROM old.knotrail_doubt";
                    db.execute_batch(put).unwrap();
                }
            }
            if by_cause {
                let drop =
                    "DELETE FROM knotrail_placed; DELETE FROM knotrail_derived WHERE session<>0";
                db.execute_batch(drop).unwrap();
            }
            seal::seal(&db);
            db.execute_batch("COMMIT").unwrap();
            drop(db);
            match saver {
                Saver::Nobody => {}
                Saver::New => {
                    let mut new = desk.session(0, LIMITS);
                    desk.save_or_forget("third", &mut new, &mut refused);
                }
                Saver::Running => {
                    opened.observe(&desk.graph(), [(PROMPT, 0.75)]).unwrap();
                    desk.save_or_forget(NAME, &mut opened, &mut refused);
                }
            }
            for name in [OTHER, NAME] {
                if name == NAME && saver == Saver::Running {
                    // It has a tick more than the right one here.
                    continue;
                }
                let is_accepted = desk.audit(name).is_ok();
                let mut again = desk.open(name);
                if settled(&mut again, &desk.graph()) != right {
                    wrong.push(format!(
                        "{name}: older {tables:?}, doubt {doubt:?}, by cause {by_cause}, {saver:?} saved, audit accepts {is_accepted}"
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} served a refuted value in {all_cases} cases:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // Somebody saves in 84 of the cases. In 4 the results are still those that were vouched for.
    assert_eq!((all_cases, refused), (126, 80));
}
