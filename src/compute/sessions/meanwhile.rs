//! What a compaction does to a session: one that is saved meanwhile, and the index that
//! one opens with.
use super::{again::Moment, Sessions};
use crate::{
    compute::{
        log::tables::{self, Heard},
        memo::{Recall, Recalled},
        Budget, Call, Codec, DeclaredIndex, Evolution, Evolve, Finding, Operations, Options,
        Refusal, Session, Trust, Unmade, Unopened,
    },
    ordered2::{
        commit,
        outside::{Outside, Source},
        Body, Durability, Edit, Failure, Graph, Occurrence, Repository, Store, Verify,
    },
    pin, Error, Pin,
};
use std::{env, fs, process, sync::Arc};

pub(super) struct Given;
impl Operations for Given {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
pub(super) struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn put(id: u64) -> Edit {
    Edit::PutNode(id, Body::new("Given", id, &[]).unwrap())
}
/// The session follows a commit that is in the repository but that nothing named
/// when the compaction began. The save finds it there and does not write it again,
/// so the compaction must not drop it.
#[test]
fn a_session_that_was_saved_during_a_compaction_is_whole_after_it() {
    let dir = env::temp_dir().join(format!("knotrail-meanwhile-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let learned = commit(&store, &[first], &[put(2)]).unwrap();
    let orphan = |_: &rusqlite::Transaction<'_>| Ok::<_, Failure>(());
    let none = |_| Failure::from(Error::Missing);
    repo.save_with(&[&learned], (&[], none), (None, None), orphan)
        .unwrap();
    let learned = learned.admit(&mut store).unwrap();

    let mut other = Repository::open(&file, Durability::System).unwrap();
    let sessions = Arc::new(Sessions::of(&mut other, Bytes, 1 << 20).unwrap());
    let graph = Graph::open(&store, learned).unwrap();
    let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, [(1, 5), (2, 6)]).unwrap();
    let mut is_saved = false;
    let compacted = repo.compact_with(&store, (9, false), |db| {
        let roots = tables::named(db)?;
        if !is_saved {
            sessions.save(&mut other, "late", &mut session).unwrap();
            is_saved = true;
        }
        Ok(roots)
    });
    // It may see this and give up, but then it has dropped nothing.
    let is_fine = matches!(&compacted, Ok(_) | Err(Failure::Graph(Error::Stale)));
    assert!(is_fine, "{compacted:?}");
    for _ in 0..2 {
        let fresh = other.load(Verify::Now).unwrap();
        other.check_heads(&fresh, 9).unwrap();
        let again = sessions.open(&other, "late", Given, &fresh, Options::DEFAULT);
        let again = again.unwrap().unwrap();
        assert_eq!((again.value(0, 1), again.value(0, 2)), (Some(&5), Some(&6)));
        assert_eq!(again.revision(), learned);
        // The next one keeps it as well.
        repo.compact(&fresh, &[], 9).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}
/// Says this of every object that the store does not hold.
struct Broken(Error);
impl Source for Broken {
    fn length(&self, _: &Pin) -> Result<Option<usize>, Error> {
        Err(self.0)
    }
    fn read(&self, _: &Pin) -> Result<Option<Vec<u8>>, Error> {
        Err(self.0)
    }
    fn size(&self) -> (usize, usize) {
        (0, 0)
    }
    fn hold_directories(&self, _: Option<usize>) {}
}
impl Evolve for Given {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        vec![put(100 + value)]
    }
}
/// A learned graph that could not be read just then is not lost. So nothing is learned
/// again, and no checkpoint is passed over.
#[test]
fn a_learned_graph_is_learned_again_only_if_it_is_lost_or_damaged() {
    let mut repo = Repository::create(":memory:".as_ref(), Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let base = first.clone();
    let first = first.admit(&mut store).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
    let graph = Graph::open(&store, first).unwrap();
    let mut evolution = Evolution::new(Given, &graph, Options::DEFAULT).unwrap();
    for value in 0..3 {
        evolution.observe(&mut store, [(1, value)]).unwrap();
    }
    sessions
        .save_evolution(&mut repo, "one", &mut evolution)
        .unwrap();
    let checkpoint = evolution.checkpoint(&store, &Bytes).unwrap();
    sessions
        .save_evolution_checkpoint(&mut repo, "one", &mut evolution, &checkpoint)
        .unwrap();
    let log = sessions.log(&repo, "one").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    const FREE: Budget = Budget::UNLIMITED;
    const PLAIN: Options = Options::DEFAULT;
    let receipt = log.verify_evolution(entry, Given, &Bytes, &mut store, PLAIN, FREE);
    assert_eq!(evolution.admit(&receipt.unwrap()), Ok(true));
    sessions
        .save_evolution(&mut repo, "one", &mut evolution)
        .unwrap();
    let log = sessions.log(&repo, "one").unwrap().unwrap();

    let last = evolution.session().revision();
    for error in [Error::Unread, Error::Missing, Error::Damaged] {
        // Only the commit that it began with is at hand.
        let at_hand = || {
            let mut store = Store::new();
            base.clone().admit(&mut store).unwrap();
            store.read_from(Outside::new(Broken(error)));
            store
        };
        let opened = sessions.open_evolution(&repo, "one", Given, &mut at_hand(), PLAIN);
        let made = log.evolution(Given, &Bytes, &mut at_hand(), PLAIN, FREE);
        if error == Error::Unread {
            let unread = Refusal::Graph(Error::Unread);
            assert!(matches!(opened, Err(Unopened::Refused(e)) if e == unread));
            assert!(matches!(made, Err(Unmade::Refused { refusal, .. }) if refusal == unread));
            continue;
        }
        let opened = opened.unwrap().unwrap();
        assert_eq!(opened.session().revision(), last, "{error:?}");
        assert_eq!(opened.trust(), Trust::Unquestioned);
        assert_eq!(made.unwrap().session().revision(), last, "{error:?}");
    }
}
/// A session that runs reads its index on use. So one that only could not be read just
/// then is not dropped, and the compaction is refused. In memory, because a compaction
/// reads the index through the store of its caller there.
#[test]
fn a_compaction_drops_an_index_only_if_it_is_lost_or_damaged() {
    let dir = env::temp_dir().join(format!("knotrail-index-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    // A compaction empties the cache for the log beside its file.
    fs::write(dir.join("graph-wal"), []).unwrap();
    let packs = || {
        let names = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap());
        let is_pack = |entry: &fs::DirEntry| entry.path().extension().is_some_and(|e| e == "pack");
        names.filter(is_pack).count()
    };
    let mut repo = Repository::create(":memory:".as_ref(), Durability::System).unwrap();
    repo.pack_beside(file);
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
    let graph = Graph::open(&store, first).unwrap();
    let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, [(1, 5)]).unwrap();
    sessions.save(&mut repo, "indexed", &mut session).unwrap();
    let index = DeclaredIndex::build(&Given, &graph).unwrap();
    sessions.save_index(&mut repo, "indexed", &index).unwrap();
    let pin = index.pin();
    let is_kept = |repo: &Repository| {
        let store = repo.load(Verify::Now).unwrap();
        DeclaredIndex::open(&store, pin).is_ok()
    };

    store.read_from(Outside::new(Broken(Error::Unread)));
    let refused = repo.compact(&store, &[], 9);
    let is_named = matches!(refused, Err(Failure::Graph(Error::Unread)));
    assert!(is_named, "{refused:?}");
    assert_eq!((is_kept(&repo), packs()), (true, 0));

    let whole = repo.load(Verify::Now).unwrap();
    repo.compact(&whole, &[], 9).unwrap();
    assert_eq!((is_kept(&repo), packs()), (true, 1));

    for error in [Error::Missing, Error::Damaged] {
        sessions.save_index(&mut repo, "indexed", &index).unwrap();
        assert!(is_kept(&repo));
        store.read_from(Outside::new(Broken(error)));
        repo.compact(&store, &[], 9).unwrap();
        assert!(!is_kept(&repo), "{error:?}");
    }
    fs::remove_dir_all(&dir).unwrap();
}
/// Somebody else finds a result to be wrong, or writes results and knows nothing of that.
/// Whoever looks something up is told in the same transaction.
#[test]
fn whoever_looks_something_up_hears_of_a_refutation() {
    let dir = env::temp_dir().join(format!("knotrail-heard-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
    let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, [(1, 5)]).unwrap();
    sessions.save(&mut repo, "one", &mut session).unwrap();
    let checkpoint = session.checkpoint(&graph, &Bytes).unwrap();
    sessions
        .save_checkpoint(&mut repo, "one", &mut session, &checkpoint)
        .unwrap();
    let log = sessions.log(&repo, "one").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let (options, budget) = (Options::DEFAULT, Budget::UNLIMITED);
    let receipt = log.verify_session(entry, Given, &Bytes, &store, options, budget);
    let mut receipt = receipt.unwrap();
    receipt.finding = Some(Finding::Result { tick: 0, node: 1 });

    let results = "SELECT count(*) FROM knotrail_result";
    let count = |db: &rusqlite::Connection| db.query_row(results, [], |r| r.get::<_, i64>(0));
    let reader = sessions.reader.clone().unwrap();
    let hear = |known| super::lock(&reader).look(known, |_| ()).unwrap();
    let none = Some(tables::NOTHING);
    assert_eq!(hear(none), Heard::Same((), 0));
    assert_eq!(hear(None), Heard::Unsure);
    assert_eq!(session.admit(&receipt), Ok(true));
    // What is read together with the answer is from the same time, whoever writes then.
    let looked = super::lock(&reader).look(none, |tx| {
        sessions.save(&mut repo, "one", &mut session).unwrap();
        count(tx).unwrap()
    });
    assert_eq!(looked.unwrap(), Heard::Same(1, 0));
    let now = repo.read(|tx| tables::refutations(tx)).unwrap();
    // All results were dropped with that, so they have another number.
    let Heard::Same((), epoch) = hear(now) else {
        panic!("nobody vouches for the results");
    };
    assert_ne!(epoch, 0);
    for _ in 0..2 {
        assert_eq!(hear(none), Heard::Refuted);
        assert_eq!(hear(now), Heard::Same((), epoch));
        assert_eq!(hear(None), Heard::Unsure);
    }

    let other = rusqlite::Connection::open(&file).unwrap();
    // Each is taken back by the line behind it.
    for (harm, repair) in [
        (
            "CREATE TABLE kept AS SELECT * FROM knotrail_derived WHERE session=0;
             DELETE FROM knotrail_derived WHERE session=0",
            "INSERT INTO knotrail_derived SELECT * FROM kept; DROP TABLE kept",
        ),
        (
            "ALTER TABLE knotrail_doubt RENAME TO away",
            "ALTER TABLE away RENAME TO knotrail_doubt",
        ),
    ] {
        other.execute_batch(harm).unwrap();
        assert_eq!(hear(now), Heard::Unsure, "{harm}");
        // The logs still say what was refuted.
        assert_eq!(hear(none), Heard::Refuted, "{harm}");
        other.execute_batch(repair).unwrap();
        assert!(matches!(hear(now), Heard::Same(..)), "{repair}");
    }
    // Somebody writes results and knows nothing of the row. The next save here knows, and
    // may not vouch for them. So it is refused until somebody drops them.
    let foreign = "UPDATE knotrail_derived SET digest=randomblob(32) WHERE session=0";
    let lost = "DELETE FROM knotrail_doubt";
    for harm in [foreign, lost] {
        let graph = Graph::open(&store, first).unwrap();
        let mut two = Session::new(Given, &graph, Options::DEFAULT).unwrap();
        two.observe(&graph, [(1, 70)]).unwrap();
        sessions
            .save(&mut repo, &format!("two {harm}"), &mut two)
            .unwrap();
        assert!(count(&other).unwrap() > 0);
        other.execute_batch(harm).unwrap();
        assert_eq!(hear(now), Heard::Unsure, "{harm}");
        let mut three = Session::new(Given, &graph, Options::DEFAULT).unwrap();
        three.observe(&graph, [(1, 80)]).unwrap();
        let name = format!("three {harm}");
        let refused = sessions.save(&mut repo, &name, &mut three);
        assert!(matches!(refused, Err(tables::Failed::Suspect)), "{harm}");
        sessions.forget_results(&mut repo).unwrap();
        sessions.save(&mut repo, &name, &mut three).unwrap();
        assert!(matches!(hear(now), Heard::Same(..)), "{harm}");
        let of = |session: &Session<Given>| session.cause(0, 1).unwrap();
        let has = |session| {
            let found = sessions.recall(now, &of(session));
            matches!(found, Recalled::Found(..))
        };
        assert_eq!((has(&two), has(&three)), (false, true), "{harm}");
    }
    // Without the row and with a damaged session nobody can tell.
    let harm = "DROP TABLE knotrail_doubt; UPDATE knotrail_session SET digest=zeroblob(32)";
    other.execute_batch(harm).unwrap();
    assert_eq!([now, none].map(hear), [Heard::Unsure; 2]);
    fs::remove_dir_all(&dir).unwrap();
}
/// After a refutation all results are compared with their count. That takes longer the more
/// there are, so a save and the lookups behind it leave it out while nobody else writes.
/// Whatever is not certain costs a comparison, and a result that was tampered with is not used.
#[test]
fn results_are_compared_again_only_if_somebody_else_can_have_written() {
    let dir = env::temp_dir().join(format!("knotrail-compared-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[put(1)]).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, 1 << 20).unwrap());
    let mut wrong = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    wrong.observe(&graph, [(1, 5)]).unwrap();
    sessions.save(&mut repo, "wrong", &mut wrong).unwrap();
    let checkpoint = wrong.checkpoint(&graph, &Bytes).unwrap();
    sessions
        .save_checkpoint(&mut repo, "wrong", &mut wrong, &checkpoint)
        .unwrap();
    let log = sessions.log(&repo, "wrong").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let (options, budget) = (Options::DEFAULT, Budget::UNLIMITED);
    let receipt = log.verify_session(entry, Given, &Bytes, &store, options, budget);
    let mut receipt = receipt.unwrap();
    receipt.finding = Some(Finding::Result { tick: 0, node: 1 });

    let mut session = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    let mut value = 100;
    let mut save = |sessions: &Arc<Sessions<Bytes>>, repo: &mut Repository| {
        value += 1;
        session.observe(&graph, [(1, value)]).unwrap();
        // The save after a refutation gives it up.
        let cause = session.cause(session.ticks() - 1, 1).unwrap();
        tables::COMPARED.set(0);
        let saved = sessions.save(repo, "one", &mut session);
        (saved.is_ok(), tables::COMPARED.replace(0), cause)
    };
    let recall = |cause: &Pin| {
        let known = repo_refuted(&file);
        let found = matches!(sessions.recall(known, cause), Recalled::Found(..));
        (found, tables::COMPARED.replace(0))
    };
    // Nothing was refuted, and nobody ever compares.
    let (_, compared, cause) = save(&sessions, &mut repo);
    assert_eq!((compared, recall(&cause)), (0, (true, 0)));
    assert_eq!(wrong.admit(&receipt), Ok(true));
    sessions.save(&mut repo, "wrong", &mut wrong).unwrap();
    // The session hears of it and gives up what it has. Then it goes on as before.
    save(&sessions, &mut repo);
    for _ in 0..4 {
        let (is_saved, compared, cause) = save(&sessions, &mut repo);
        assert_eq!((is_saved, compared), (true, 0));
        assert_eq!([recall(&cause); 2], [(true, 0); 2]);
    }

    let other = rusqlite::Connection::open(&file).unwrap();
    let touch = |number: u32| {
        let sql = format!("CREATE TABLE other_{number}(a)");
        other.execute_batch(&sql).unwrap();
    };
    // Somebody writes before the lookup, which finds out by itself, and the next save too.
    let (.., cause) = save(&sessions, &mut repo);
    touch(1);
    assert_eq!([recall(&cause), recall(&cause)], [(true, 1), (true, 0)]);
    let (is_saved, compared, cause) = save(&sessions, &mut repo);
    assert_eq!((is_saved, compared), (true, 1));
    // That one says it to the lookups again.
    assert_eq!(recall(&cause), (true, 0));
    // Somebody writes between the save and the moment when the lookups hear of it.
    let late = rusqlite::Connection::open(&file).unwrap();
    let mut is_done = false;
    *super::lock(&sessions.during) = Some(Box::new(move |moment| {
        if moment == Moment::Committed && !is_done {
            late.execute_batch("CREATE TABLE late(a)").unwrap();
            is_done = true;
        }
    }));
    let (.., cause) = save(&sessions, &mut repo);
    assert_eq!([recall(&cause), recall(&cause)], [(true, 1), (true, 0)]);
    assert_eq!(save(&sessions, &mut repo).1, 1);
    // A save that fails leaves nothing that the next one relies on.
    repo.refuse_next_save();
    assert!(!save(&sessions, &mut repo).0);
    let (is_saved, compared, _) = save(&sessions, &mut repo);
    assert_eq!((is_saved, compared), (true, 1));
    // Nor does one that is not sure of the pages that it wrote.
    repo.doubt_next_save();
    save(&sessions, &mut repo);
    assert!(save(&sessions, &mut repo).1 > 0);
    // Another connection knows nothing of all that, and this one notices that it wrote.
    let mut beside = Repository::open(&file, Durability::System).unwrap();
    let theirs = Arc::new(Sessions::of(&mut beside, Bytes, 1 << 20).unwrap());
    let mut two = Session::new(Given, &graph, Options::DEFAULT).unwrap();
    two.observe(&graph, [(1, 9)]).unwrap();
    tables::COMPARED.set(0);
    theirs.save(&mut beside, "two", &mut two).unwrap();
    assert_eq!(tables::COMPARED.replace(0), 1);
    assert_eq!(save(&sessions, &mut repo).1, 1);

    // One result is gone and its count is not. That is noticed by whoever comes first, and a
    // save is refused until all are dropped. Then it writes what its session computed itself.
    let foreign = two.cause(0, 1).unwrap();
    assert!(recall(&foreign).0);
    for is_looked_up in [false, true] {
        let (.., cause) = save(&sessions, &mut repo);
        let (.., last) = save(&sessions, &mut repo);
        assert_eq!(recall(&cause), (true, 0));
        let gone = "DELETE FROM knotrail_result WHERE cause=?1";
        assert_eq!(other.execute(gone, [cause]).unwrap(), 1);
        if is_looked_up {
            assert_eq!(recall(&last), (false, 1));
        }
        let (is_saved, compared, _) = save(&sessions, &mut repo);
        assert!(!is_saved && compared > 0);
        sessions.forget_results(&mut repo).unwrap();
        assert!(save(&sessions, &mut repo).0);
        assert_eq!(
            [&last, &foreign].map(|cause| recall(cause).0),
            [true, false]
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}
/// What was refuted in this file, as another connection finds it.
fn repo_refuted(file: &std::path::Path) -> Option<Pin> {
    let db = rusqlite::Connection::open(file).unwrap();
    let refuted = tables::refutations(&db).unwrap();
    // This may have compared something for itself.
    refuted
}
