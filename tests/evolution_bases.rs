#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an evolution does if the store cannot find or read one of its commits.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;
use knotrail::{compute::*, ordered2::*, Error, Pin};
use learning::{base, LIMITS};
use logged::{Bits, Pupil, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{path::PathBuf, sync::Arc};

const NAME: &str = "evolution";
/// Room for saved results, in bytes.
const ROOM: u64 = 1 << 24;
type Learner = Evolution<Pupil>;

/// A repository with three graphs, and an evolution that began on the first one, went on
/// from the second and then from the first again.
struct World {
    folder: Scratch,
    repository: Repository,
    sessions: Arc<Sessions<Bits>>,
    bases: [Pin; 3],
    evolution: Learner,
}
impl World {
    fn new() -> Self {
        let folder = Scratch::new();
        let mut repository =
            Repository::create(&folder.0.join("graph"), Durability::System).unwrap();
        let bases = [0.0, 0.25, 1.5].map(|weight| {
            let made = commit(&Store::new(), &[], &base(weight)).unwrap();
            repository
                .publish(&format!("base{weight}"), &made, &[])
                .unwrap();
            made.pin()
        });
        let sessions = Arc::new(Sessions::of(&mut repository, Bits, ROOM).unwrap());
        let mut store = repository.load(Verify::OnRead).unwrap();
        let first = Graph::open(&store, bases[0]).unwrap();
        let mut evolution = Evolution::new(Pupil::new(3), &first, LIMITS).unwrap();
        for prompt in [1.0, 0.75, 0.375, 0.5] {
            let given = [(PROMPT, prompt), (WAITS, 1.0)];
            evolution.observe(&mut store, given).unwrap();
        }
        evolution.rebase(&mut store, bases[1]).unwrap();
        evolution.rebase(&mut store, bases[0]).unwrap();
        let mut world = Self {
            folder,
            repository,
            sessions,
            bases,
            evolution,
        };
        world.save();
        world
    }
    fn save(&mut self) {
        let (repository, evolution) = (&mut self.repository, &mut self.evolution);
        self.sessions
            .save_evolution(repository, NAME, evolution)
            .unwrap();
    }
    fn file(&self) -> PathBuf {
        self.folder.0.join("graph")
    }
    /// A store that keeps nothing of what it reads.
    fn store(&self) -> Store<'static> {
        let mut store = self.repository.load(Verify::OnRead).unwrap();
        store.hold_at_most(0);
        store
    }
    fn open(&mut self, store: &mut Store<'_>) {
        let (repository, ops) = (&self.repository, Pupil::new(3));
        let opened = self
            .sessions
            .open_evolution(repository, NAME, ops, store, LIMITS);
        self.evolution = opened.unwrap().unwrap();
    }
    fn log(&self) -> Log {
        let log = self.sessions.log(&self.repository, NAME).unwrap();
        log.unwrap()
    }
    /// Let a receipt say that a result was wrong.
    fn doubt(&mut self, store: &mut Store<'_>) {
        let point = self.evolution.checkpoint(store, &Bits).unwrap();
        let (repository, evolution) = (&mut self.repository, &mut self.evolution);
        self.sessions
            .save_evolution_checkpoint(repository, NAME, evolution, &point)
            .unwrap();
        let log = self.log();
        let entry = log.entries().last().unwrap().number();
        let (ops, all) = (Pupil::new(3), Budget::UNLIMITED);
        let receipt = log.verify_evolution(entry, ops, &Bits, store, LIMITS, all);
        let mut receipt = receipt.unwrap();
        receipt.finding = Some(Finding::Result { tick: 1, node: 5 });
        self.evolution.admit(&receipt).unwrap();
        self.save();
    }
    /// Take all segments out of the file, or put them back.
    fn hide(&self, is_hidden: bool) {
        let database = Connection::open(self.file()).unwrap();
        database.pragma_update(None, "foreign_keys", false).unwrap();
        database
            .execute_batch(match is_hidden {
                true => {
                    "CREATE TABLE aside AS SELECT * FROM knotrail_segment;
                     DELETE FROM knotrail_segment"
                }
                false => {
                    "INSERT INTO knotrail_segment SELECT * FROM aside;
                     DROP TABLE aside"
                }
            })
            .unwrap();
    }
}
/// How the evolution came to be that is asked.
#[derive(Clone, Copy, Debug)]
enum Made {
    Here,
    Opened,
    Followed,
}
const ALL: [Made; 3] = [Made::Here, Made::Opened, Made::Followed];

impl World {
    fn made(made: Made) -> (Self, Store<'static>) {
        let mut world = Self::new();
        let mut store = world.store();
        match made {
            Made::Here => {}
            Made::Opened => world.open(&mut store),
            Made::Followed => {
                let (ops, all) = (Pupil::new(3), Budget::UNLIMITED);
                let log = world.log();
                let followed = log.evolution(ops, &Bits, &mut store, LIMITS, all);
                world.evolution = followed.unwrap();
            }
        }
        (world, store)
    }
}
/// `Missing` says that the caller asked for something that is not there. What the log names
/// was there, so the file lacks it.
#[test]
fn a_commit_that_the_log_names_is_not_called_missing() {
    for made in ALL {
        let (mut world, mut store) = World::made(made);
        let [first, second, other] = world.bases;
        world.hide(true);
        for (base, expected) in [
            (first, Error::Incomplete),
            (second, Error::Incomplete),
            // The evolution never saw these.
            (other, Error::Missing),
            ([7; 32], Error::Missing),
        ] {
            let refused = world.evolution.rebase(&mut store, base).unwrap_err();
            assert_eq!(refused, Refusal::Graph(expected), "{made:?}");
        }
        world.hide(false);
        world.evolution.rebase(&mut store, other).unwrap();
        world.hide(true);
        // Now it knows that one too, also before a save.
        let refused = world.evolution.rebase(&mut store, other).unwrap_err();
        assert_eq!(refused, Refusal::Graph(Error::Incomplete), "{made:?}");
    }
}
/// The same for learning again, where the caller need not name a commit at all.
#[test]
fn learning_again_does_not_call_its_own_base_missing() {
    for is_opened in [false, true] {
        let mut world = World::new();
        let mut store = world.store();
        world.doubt(&mut store);
        store = world.store();
        if is_opened {
            world.open(&mut store);
        }
        let [first, second, other] = world.bases;
        world.hide(true);
        for (base, expected) in [
            (None, Error::Incomplete),
            (Some(first), Error::Incomplete),
            (Some(second), Error::Incomplete),
            (Some(other), Error::Missing),
            (Some([7; 32]), Error::Missing),
        ] {
            let refused = world.evolution.begin_again(&store, base, []).unwrap_err();
            assert_eq!(refused, Refusal::Graph(expected), "opened: {is_opened}");
        }
        let refused = world.evolution.learn_again(&mut store).unwrap_err();
        assert_eq!(refused, Refusal::Graph(Error::Incomplete));
        world.hide(false);
        // Once it began on that one, it knows it too.
        world
            .evolution
            .begin_again(&store, Some(other), [])
            .unwrap();
        let fresh = world.store();
        world.hide(true);
        let refused = world.evolution.begin_again(&fresh, Some(other), []);
        assert_eq!(refused.unwrap_err(), Refusal::Graph(Error::Incomplete));
        world.hide(false);
        world.evolution.begin_again(&store, None, []).unwrap();
        assert!(world
            .evolution
            .learn_again(&mut store)
            .unwrap()
            .is_complete());
    }
}
/// The segments with the learned graphs begin with zeros. That is damage and no other
/// format, so they are learned again, and a store that is open reads them once they are whole.
#[test]
fn a_damaged_beginning_of_what_was_learned_is_learned_again() {
    let mut world = World::new();
    let ticks = world.evolution.session().ticks();
    let commits = |evolution: &Learner| -> Vec<Pin> {
        let session = evolution.session();
        (0..=ticks)
            .filter_map(|tick| session.revision_at(tick))
            .collect()
    };
    let learned = commits(&world.evolution);
    let tip = *learned.last().unwrap();
    assert!(!world.bases.contains(&tip));
    let (store, mut other) = (world.store(), world.store());
    let database = Connection::open(world.file()).unwrap();
    // The first three hold the graphs to start from.
    database
        .execute_batch(
            "CREATE TABLE aside AS SELECT part, data FROM knotrail_part WHERE part IN
               (SELECT part FROM knotrail_segment WHERE sequence>3);
             UPDATE knotrail_part SET data=zeroblob(length(data))
               WHERE part IN (SELECT part FROM aside);",
        )
        .unwrap();
    let harmed: i64 = database
        .query_row("SELECT count(*) FROM aside", [], |row| row.get(0))
        .unwrap();
    assert!(harmed > 0);
    let refused = Graph::open(&store, tip).map(drop);
    assert_eq!(refused, Err(Error::Damaged));
    world.open(&mut other);
    assert_eq!(commits(&world.evolution), learned);
    database
        .execute_batch(
            "UPDATE knotrail_part SET data=aside.data FROM aside
               WHERE aside.part=knotrail_part.part;
             DROP TABLE aside",
        )
        .unwrap();
    Graph::open(&store, tip).unwrap();
}
