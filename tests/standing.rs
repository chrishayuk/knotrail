#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Whether a published replacement still holds after later edits by others.
use knotrail::{
    compute::{Call, Operations, Options, Refusal as Stopped, Session, Wait, CAUSE_VERSION},
    ordered2::*,
    pin,
    substitution::*,
    Error, Id, Pin,
};
use std::{collections::BTreeSet, path::Path};

const MAIN: &str = "main";
const HISTORY: usize = 100;
/// Labels of the operations.
mod cell {
    /// What was observed, or zero.
    pub const INPUT: &str = "Input";
    /// The same, ten times.
    pub const TENFOLD: &str = "Tenfold";
    /// Waits until something is observed.
    pub const GIVEN: &str = "Given";
    pub const SUM: &str = "Sum";
    pub const TWICE: &str = "Twice";
    pub const NEGATIVE: &str = "Negative";
    /// Twice, as long as the result is no more than [`super::CAP`].
    pub const CAPPED: &str = "Capped";
}
const CAP: i64 = 20;
#[derive(Clone)]
struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/standing/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn waits(&self, call: &Call<'_, i64>) -> Result<Vec<Wait>, ()> {
        let is_open = call.node.record.label == cell::GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let sum: i64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let observed = call.observed.copied();
        Ok(match call.node.record.label {
            cell::INPUT => observed.unwrap_or(0),
            cell::TENFOLD => observed.unwrap_or(0) * 10,
            cell::GIVEN => observed.ok_or(())?,
            cell::SUM => sum,
            cell::TWICE => sum * 2,
            cell::NEGATIVE => -sum,
            cell::CAPPED => (sum * 2).min(CAP),
            _ => return Err(()),
        })
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn wire(id: Id, target: Id) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("Reads", id, &[]).unwrap(),
    }
}
fn row(owner: Id, uses: &[(Id, Id)]) -> Edit {
    let uses = uses.iter().map(|(id, target)| wire(*id, *target));
    Edit::SetRow(owner, uses.collect())
}
/// Inputs 1 and 2, then 3 = 1 + 1 and 4 = 3 + 2, a reader of 4 in 5 and in 6,
/// and 9, which waits and which nothing reads.
fn sheet() -> Vec<Edit> {
    vec![
        node(1, cell::INPUT),
        node(2, cell::INPUT),
        node(3, cell::SUM),
        node(4, cell::SUM),
        node(5, cell::SUM),
        node(6, cell::NEGATIVE),
        node(9, cell::GIVEN),
        row(3, &[(10, 1), (11, 1)]),
        row(4, &[(12, 3), (13, 2)]),
        row(5, &[(14, 4)]),
        row(6, &[(15, 4)]),
    ]
}
/// The right one: 3 = 2 * 1.
fn twice() -> Vec<Edit> {
    vec![node(3, cell::TWICE), row(3, &[(10, 1)])]
}
/// The wrong one: the same up to 20.
fn capped() -> Vec<Edit> {
    vec![node(3, cell::CAPPED), row(3, &[(10, 1)])]
}
/// 7 = 1 + 1 + 2 in place of 3 and 4.
fn merged() -> Vec<Edit> {
    vec![
        node(7, cell::SUM),
        row(7, &[(20, 1), (21, 1), (22, 2)]),
        row(4, &[]),
        row(3, &[]),
        Edit::RemoveNode(3),
        Edit::RemoveNode(4),
        Edit::ReplaceEdge(wire(14, 7)),
        Edit::ReplaceEdge(wire(15, 7)),
    ]
}
/// What is observed for 1 and 2, tick by tick.
const TICKS: &[(i64, i64)] = &[(0, 0), (7, 1), (-4, 2)];
fn panel(ticks: &[(i64, i64)]) -> Panel<Sheet, impl Fn() -> Sheet> {
    Panel {
        operations: || Sheet,
        options: Options {
            operations: 1000,
            workers: 1,
            remembered: 0,
            ..Options::DEFAULT
        },
        observations: ticks.iter().map(|(a, b)| vec![(1, *a), (2, *b)]).collect(),
        from: 0,
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed: 3,
    }
}
type Asked = Result<Standing<Behaviour>, Refusal<Stopped<()>>>;
/// A repository in which one replacement was accepted and published.
struct World {
    db: Repository,
    store: Store<'static>,
    root: Pin,
    receipt: Receipt,
    tip: Pin,
}
impl World {
    fn new(region: &[Id], edits: &[Edit]) -> Self {
        let mut db = Repository::create(Path::new(":memory:"), Durability::Device).unwrap();
        let first = commit(&Store::new(), &[], &sheet()).unwrap();
        let root = db.publish(MAIN, &first, &[]).unwrap();
        let mut world = Self {
            store: db.load(Verify::Now).unwrap(),
            db,
            root,
            receipt: Receipt {
                causes: CAUSE_VERSION,
                original: root,
                candidate: root,
                region: BTreeSet::new(),
                edits: vec![],
                contract: root,
                span: None,
                before: vec![],
                after: vec![],
                verdict: Verdict::Rejected,
            },
            tip: root,
        };
        world.receipt = world.replace(region, edits, &panel(TICKS));
        world
    }
    /// Publish a replacement of the head.
    fn replace<C: Contract<Error: std::fmt::Debug>>(
        &mut self,
        region: &[Id],
        edits: &[Edit],
        contract: &C,
    ) -> Receipt {
        let proposal = Proposal {
            original: self.tip,
            region: &region.iter().copied().collect(),
            edits,
        };
        let done = substitute(&mut self.db, MAIN, proposal, contract).unwrap();
        self.tip = done.receipt.candidate;
        assert_eq!(self.db.head(MAIN).unwrap(), Some(self.tip));
        self.store = self.db.load(Verify::Now).unwrap();
        done.receipt
    }
    /// Somebody else edits the head.
    fn edit(&mut self, edits: &[Edit]) -> Pin {
        let next = commit(&self.store, &[self.tip], edits).unwrap();
        self.publish(&next)
    }
    fn publish(&mut self, next: &Commit) -> Pin {
        self.tip = self.db.publish(MAIN, next, &[]).unwrap();
        self.store = self.db.load(Verify::Now).unwrap();
        self.tip
    }
    fn take_back(&mut self) -> Pin {
        let back = revert(&self.store, self.tip, self.receipt.candidate, HISTORY).unwrap();
        let Merged::Clean(back) = back else {
            panic!("{back:?}");
        };
        self.publish(&back)
    }
    fn ask_at(&mut self, commit: Pin, ticks: &[(i64, i64)]) -> Asked {
        let receipt = self.receipt.clone();
        requalify_at(&mut self.store, &receipt, commit, HISTORY, &panel(ticks))
    }
    fn ask(&mut self) -> Asked {
        self.ask_at(self.tip, TICKS)
    }
    fn verdict(&mut self) -> Verdict {
        self.ask().unwrap().check.verdict
    }
    fn displaced(&mut self) -> Displaced {
        match self.ask() {
            Err(Refusal::Displaced(why)) => why,
            other => panic!("{other:?}"),
        }
    }
    fn state(&self, commit: Pin) -> Pin {
        Graph::open(&self.store, commit).unwrap().state()
    }
}
fn difference(asked: &Standing<Behaviour>) -> Option<(u64, Point)> {
    let (a, b) = (&asked.without.evidence, &asked.with.evidence);
    a.first_difference(b)
}

#[test]
fn a_replacement_is_compared_with_the_same_later_commit_without_it() {
    let mut world = World::new(&[3, 4], &merged());
    // Straight after it was made, this is the original question.
    let first = world.ask().unwrap();
    assert_eq!(world.state(first.check.without), world.state(world.root));
    assert_eq!(first.check.verdict, Verdict::Accepted);
    assert_eq!(first.check.before, world.receipt.before);

    let tip = world.edit(&[node(1, cell::TENFOLD), node(6, cell::TWICE)]);
    let asked = world.ask().unwrap();
    let check = &asked.check;
    assert_eq!(check.verdict, Verdict::Accepted);
    assert_eq!(check.commit, tip);
    assert_eq!(check.receipt, world.receipt.identity().unwrap());
    assert_ne!(check.before, world.receipt.before);
    assert_eq!(asked.without.part.region, [3, 4].into());
    assert_eq!(asked.with.part.region, [7].into());
    // Without it, the graph is what it would be had nobody replaced anything.
    let mut fresh = Store::new();
    let later = [node(1, cell::TENFOLD), node(6, cell::TWICE)];
    let wanted = commit(&fresh, &[], &[sheet(), later.to_vec()].concat()).unwrap();
    let wanted = wanted.admit(&mut fresh).unwrap();
    let wanted = Graph::open(&fresh, wanted).unwrap().state();
    assert_eq!(world.state(check.without), wanted);
    // Nothing was published, and asking again says the same.
    assert_eq!(world.db.head(MAIN).unwrap(), Some(tip));
    assert_eq!(world.ask().unwrap().check, *check);
}
#[test]
fn a_later_edit_outside_can_expose_a_wrong_replacement() {
    let mut world = World::new(&[3], &capped());
    assert_eq!(world.verdict(), Verdict::Accepted);
    // 1 is outside. Now it passes on ten times as much, on the same ticks.
    world.edit(&[node(1, cell::TENFOLD)]);
    let asked = world.ask().unwrap();
    assert_eq!(asked.check.verdict, Verdict::Rejected);
    assert_eq!(difference(&asked), Some((1, Point::Use(12))));
    // Asking where it was made still finds nothing.
    let receipt = world.receipt.clone();
    let there = requalify(&mut world.store, &receipt, &panel(TICKS)).unwrap();
    assert_eq!(there.is_reproduced, Some(true));
    // The right one holds after the same edit.
    let mut right = World::new(&[3], &twice());
    right.edit(&[node(1, cell::TENFOLD)]);
    assert_eq!(right.verdict(), Verdict::Accepted);
}
#[test]
fn a_later_input_can_expose_it_only_because_of_a_later_edit() {
    let mut world = World::new(&[3], &capped());
    let before = world.tip;
    let tip = world.edit(&[node(1, cell::TENFOLD)]);
    // 1 and 2 stay small. At 2 the edited graph reaches 40, the earlier one 4.
    let small = &[(0, 0), (1, 1), (1, 2)];
    let and_two = [&small[..], &[(2, 0)]].concat();
    let mut verdict = |commit, ticks: &[_]| world.ask_at(commit, ticks).unwrap().check.verdict;
    assert_eq!(verdict(tip, small), Verdict::Accepted);
    assert_eq!(verdict(tip, &and_two), Verdict::Rejected);
    assert_eq!(verdict(before, &and_two), Verdict::Accepted);
}
#[test]
fn an_input_added_later_counts_only_once_it_is_observed() {
    let mut world = World::new(&[3], &capped());
    // 1 now passes on 8, which this panel knows nothing about and which is zero.
    world.edit(&[node(8, cell::INPUT), node(1, cell::SUM), row(1, &[(30, 8)])]);
    assert_eq!(world.verdict(), Verdict::Accepted);
    let mut wider = panel(TICKS);
    wider.observations[2].push((8, CAP));
    let (receipt, tip) = (world.receipt.clone(), world.tip);
    let asked = requalify_at(&mut world.store, &receipt, tip, HISTORY, &wider).unwrap();
    assert_eq!(asked.check.verdict, Verdict::Rejected);
}
#[test]
fn a_replacement_can_be_asked_about_after_a_merge() {
    for (edits, verdict) in [(twice(), Verdict::Accepted), (capped(), Verdict::Rejected)] {
        let mut world = World::new(&[3], &edits);
        let (root, made) = (world.root, world.tip);
        let aside = commit(&world.store, &[root], &[node(1, cell::TENFOLD)]).unwrap();
        let aside = aside.admit(&mut world.store).unwrap();
        for (ours, theirs) in [(made, aside), (aside, made)] {
            let merged = merge(&world.store, ours, theirs, HISTORY).unwrap();
            let Merged::Clean(merged) = merged else {
                panic!("{merged:?}");
            };
            let tip = merged.admit(&mut world.store).unwrap();
            let asked = world.ask_at(tip, TICKS).unwrap();
            assert_eq!(asked.check.verdict, verdict);
            assert_eq!(world.state(asked.check.without), world.state(aside));
        }
    }
}
#[test]
fn a_new_reader_of_an_inner_part_is_compared_too() {
    // 3 is half of what it was, and 4 adds it twice.
    let halved = [
        node(3, cell::SUM),
        row(3, &[(10, 1)]),
        row(4, &[(12, 3), (13, 2), (23, 3)]),
    ];
    let mut world = World::new(&[3, 4], &halved);
    assert_eq!(world.verdict(), Verdict::Accepted);
    world.edit(&[node(8, cell::SUM), row(8, &[(30, 3)])]);
    let asked = world.ask().unwrap();
    assert_eq!(asked.check.verdict, Verdict::Rejected);
    assert_eq!(difference(&asked), Some((1, Point::Use(30))));
    // Another reader of what was read before changes nothing.
    let mut world = World::new(&[3, 4], &halved);
    world.edit(&[node(8, cell::SUM), row(8, &[(30, 4)])]);
    assert_eq!(world.verdict(), Verdict::Accepted);
}
#[test]
fn a_new_reader_without_any_evidence_is_not_accepted() {
    let mut world = World::new(&[3, 9], &twice());
    assert_eq!(world.verdict(), Verdict::Accepted);
    // Nobody observed 9, so nobody has seen what this use reads.
    world.edit(&[node(8, cell::SUM), row(8, &[(30, 9)])]);
    let gap = Gap::Values {
        point: Point::Use(30),
        seen: 0,
        needed: 3,
    };
    assert_eq!(world.verdict(), Verdict::Insufficient(gap.to_string()));
    let mut seen = panel(TICKS);
    for tick in &mut seen.observations {
        tick.push((9, 5));
    }
    let (receipt, tip) = (world.receipt.clone(), world.tip);
    let asked = requalify_at(&mut world.store, &receipt, tip, HISTORY, &seen).unwrap();
    assert_eq!(asked.check.verdict, Verdict::Accepted);
}
#[test]
fn a_reader_of_what_only_the_replacement_has_is_named() {
    let mut world = World::new(&[3, 4], &merged());
    world.edit(&[node(8, cell::SUM), row(8, &[(30, 1), (31, 7)])]);
    assert_eq!(world.displaced(), Displaced::Read(31));
    // The same use, but in a row that the replacement changed.
    let mut world = World::new(&[3, 4], &merged());
    world.edit(&[row(5, &[(14, 7), (31, 7)])]);
    assert_eq!(
        world.displaced(),
        Displaced::Changed(vec![Conflict::Row(5)])
    );
}
#[test]
fn a_replacement_that_was_edited_is_not_the_one_on_the_receipt() {
    let mut world = World::new(&[3], &twice());
    world.edit(&[node(3, cell::CAPPED)]);
    let changed = Displaced::Changed(vec![Conflict::Node(3)]);
    assert_eq!(world.displaced(), changed);
    // Half of it taken back. Revert alone would skip that half, and what is
    // left was never tried: 3 = 2 * (1 + 1).
    let mut world = World::new(&[3], &twice());
    world.edit(&[row(3, &[(10, 1), (11, 1)])]);
    let half = revert(&world.store, world.tip, world.receipt.candidate, HISTORY);
    assert!(matches!(half, Ok(Merged::Clean(_))));
    let changed = Displaced::Changed(vec![Conflict::Row(3)]);
    assert_eq!(world.displaced(), changed);
    // An occurrence that went, and its number given to something else.
    let mut world = World::new(&[3, 4], &merged());
    world.edit(&[node(3, cell::SUM), row(3, &[(40, 2)])]);
    let reused = vec![Conflict::Node(3), Conflict::Row(3)];
    assert_eq!(world.displaced(), Displaced::Changed(reused));
}
#[test]
fn what_the_replacement_made_unneeded_may_be_gone() {
    // 2 is no longer read. That is wrong, but it was always zero so far.
    let mut world = World::new(&[3], &twice());
    let forgets = [row(4, &[(12, 3)])];
    let zeros = panel(&[(0, 0), (7, 0), (-4, 0)]);
    world.receipt = world.replace(&[3, 4], &forgets, &zeros);
    world.edit(&[Edit::RemoveNode(2)]);
    let refused = Displaced::Changed(vec![Conflict::Combined(Error::Missing)]);
    assert_eq!(world.displaced(), refused);
}
#[test]
fn a_replacement_that_is_gone_is_not_accepted() {
    let mut world = World::new(&[3], &twice());
    let kept = world.tip;
    world.edit(&[node(6, cell::TWICE)]);
    world.take_back();
    assert_eq!(world.displaced(), Displaced::Gone);
    // By hand, to the exact original.
    let mut by_hand = World::new(&[3], &twice());
    by_hand.edit(&[node(3, cell::SUM), row(3, &[(10, 1), (11, 1)])]);
    assert_eq!(by_hand.displaced(), Displaced::Gone);
    // Made again, it is there again.
    world.edit(&twice());
    assert_eq!(world.verdict(), Verdict::Accepted);
    // It was not there before it was made, nor on a branch that never had it.
    let ask = |world: &mut World, commit| match world.ask_at(commit, TICKS) {
        Err(Refusal::Displaced(why)) => why,
        other => panic!("{other:?}"),
    };
    let root = world.root;
    assert_eq!(ask(&mut world, root), Displaced::Never);
    let aside = commit(&world.store, &[root], &[twice(), twice()].concat()).unwrap();
    let aside = aside.admit(&mut world.store).unwrap();
    assert_ne!(aside, world.receipt.candidate);
    assert_eq!(ask(&mut world, aside), Displaced::Never);
    assert!(world.ask_at(kept, TICKS).is_ok());
    // Neither an unknown commit nor a short search is an answer.
    let unknown = world.ask_at([9; 32], TICKS);
    let failed = |asked: Asked, error| matches!(asked, Err(Refusal::Failed(Failure::Graph(e))) if e == error);
    assert!(failed(unknown, Error::Missing));
    let (receipt, tip) = (world.receipt.clone(), world.tip);
    let short = requalify_at(&mut world.store, &receipt, tip, 1, &panel(TICKS));
    assert!(failed(short, Error::Limit));
}
#[test]
fn a_second_replacement_beside_it_is_kept_and_one_on_top_is_named() {
    let mut world = World::new(&[3], &twice());
    let first = world.receipt.clone();
    // Beside it: 6 = -4 becomes 6 = -(4), in another occurrence.
    let beside = [
        node(8, cell::NEGATIVE),
        row(8, &[(30, 4)]),
        node(6, cell::SUM),
        row(6, &[(15, 8)]),
    ];
    let mut watching = panel(TICKS);
    watching.watched.insert(6);
    let second = world.replace(&[6], &beside, &watching);
    assert_eq!(second.verdict, Verdict::Accepted);
    let tip = world.tip;
    for (receipt, contract) in [(&first, &panel(TICKS)), (&second, &watching)] {
        let asked = requalify_at(&mut world.store, receipt, tip, HISTORY, contract).unwrap();
        assert_eq!(asked.check.receipt, receipt.identity().unwrap());
        assert_eq!(asked.check.verdict, Verdict::Accepted);
    }
    // On top: the wrong one passes on the same ticks. The receipt of the first
    // cannot be used to vouch for it.
    let top = world.replace(&[3], &[node(3, cell::CAPPED)], &panel(TICKS));
    assert_eq!(top.verdict, Verdict::Accepted);
    let changed = Displaced::Changed(vec![Conflict::Node(3)]);
    assert_eq!(world.displaced(), changed);
    // Its own receipt is about what it replaced.
    world.receipt = top;
    let asked = world.ask().unwrap();
    assert_eq!(world.state(asked.check.without), world.state(tip));
    assert_eq!(asked.check.verdict, Verdict::Accepted);
}
#[test]
fn a_part_that_the_replacement_left_alone_may_change_or_go() {
    let mut world = World::new(&[3, 9], &twice());
    world.edit(&[Edit::RemoveNode(9)]);
    let asked = world.ask().unwrap();
    assert_eq!(asked.check.verdict, Verdict::Accepted);
    assert_eq!(asked.without.part.region, [3].into());
    // 4 belongs to the region, was left alone, and does something else now.
    let mut world = World::new(&[3, 4], &capped());
    world.edit(&[node(4, cell::NEGATIVE)]);
    assert_eq!(world.verdict(), Verdict::Accepted);
    world.edit(&[row(4, &[(12, 3), (13, 2), (32, 1)]), node(1, cell::TENFOLD)]);
    assert_eq!(world.verdict(), Verdict::Rejected);
}
#[test]
fn a_receipt_that_does_not_describe_the_commit_is_no_help() {
    let mut world = World::new(&[3], &capped());
    world.edit(&[node(1, cell::TENFOLD)]);
    let honest = world.receipt.clone();
    // Other edits than those that led to the candidate.
    world.receipt.edits = twice();
    let refused = world.ask();
    assert!(matches!(
        refused,
        Err(Refusal::Failed(Failure::Graph(Error::Invalid)))
    ));
    // A region that hides every reader leaves nothing to compare.
    world.receipt = Receipt {
        region: [1, 2, 3, 4, 5, 6, 9].into(),
        ..honest.clone()
    };
    let nothing = Verdict::Insufficient(Gap::Nothing.to_string());
    assert_eq!(world.verdict(), nothing);
    // A region without what was replaced.
    world.receipt.region = [4].into();
    let refused = world.ask();
    assert!(
        matches!(refused, Err(Refusal::Misfit(Misfit::Occurrence(3)))),
        "{refused:?}"
    );
    // What the receipt claims about itself does not matter.
    world.receipt = Receipt {
        verdict: Verdict::Accepted,
        before: vec![],
        after: vec![],
        ..honest
    };
    assert_eq!(world.verdict(), Verdict::Rejected);
}
#[test]
fn a_check_is_kept_apart_from_receipts_and_refuses_damage() {
    let mut world = World::new(&[3], &capped());
    let tip = world.edit(&[node(1, cell::TENFOLD)]);
    let check = world.ask().unwrap().check;
    check.keep(&mut world.db).unwrap();
    check.keep(&mut world.db).unwrap();
    let kept = checks(&world.db, &world.receipt).unwrap();
    assert_eq!(kept, std::slice::from_ref(&check));
    assert_eq!(
        receipts(&world.db, world.root).unwrap(),
        [world.receipt.clone()]
    );
    assert!(receipts(&world.db, tip).unwrap().is_empty());
    let other = Receipt {
        region: [3, 4].into(),
        ..world.receipt.clone()
    };
    assert!(checks(&world.db, &other).unwrap().is_empty());

    for verdict in [
        Verdict::Accepted,
        Verdict::Rejected,
        Verdict::Insufficient("no discount yet".into()),
    ] {
        let check = Check {
            verdict,
            ..check.clone()
        };
        let bytes = check.encode().unwrap();
        assert_eq!(Check::decode(&bytes), Ok(check));
        assert!(Receipt::decode(&bytes).is_err());
        assert!((0..bytes.len()).all(|len| Check::decode(&bytes[..len]).is_err()));
        assert!(Check::decode(&[&bytes[..], &[0]].concat()).is_err());
        let mut damaged = bytes.clone();
        for (at, bit) in (0..bytes.len()).flat_map(|at| (0..8).map(move |bit| (at, bit))) {
            damaged[at] ^= 1 << bit;
            assert!(Check::decode(&damaged).is_err(), "{at} {bit}");
            damaged[at] ^= 1 << bit;
        }
    }
    let receipt = world.receipt.encode().unwrap();
    assert_eq!(Check::decode(&receipt), Err(Error::Unsupported));
}
/// Whatever others edit, an answer is about their edits on the original graph,
/// and equals what running both graphs from nothing says.
#[test]
fn random_later_edits_are_judged_as_the_two_graphs_say() {
    let mut x = 1u64;
    let mut below = |n: usize| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as usize % n
    };
    let labels = [cell::SUM, cell::TWICE, cell::NEGATIVE, cell::TENFOLD];
    let replacements = [twice(), capped(), merged()];
    let worlds = replacements.map(|edits| World::new(&[3, 4], &edits));
    let (mut counts, mut apart) = ([0; 3], 0);
    for turn in 0..2000 {
        let world = &worlds[turn % worlds.len()];
        let mut edits = vec![];
        for edge in 0..1 + below(3) {
            let id = (1 + below(9)) as Id;
            let targets: Vec<Id> = (0..below(3)).map(|_| (1 + below(9)) as Id).collect();
            let uses = (100 + 10 * edge as Id..).zip(targets);
            edits.extend(match below(4) {
                0 => vec![node(id, labels[below(labels.len())])],
                1 => vec![node(8, cell::SUM), row(8, &uses.collect::<Vec<_>>())],
                2 => vec![row(id, &uses.collect::<Vec<_>>())],
                _ => vec![row(id, &[]), Edit::RemoveNode(id)],
            });
        }
        // Often with more than the capped one can take.
        edits.extend((below(2) == 0).then(|| node(1, cell::TENFOLD)));
        let mut store = world.db.load(Verify::Now).unwrap();
        let Ok(later) = commit(&store, &[world.receipt.candidate], &edits) else {
            continue;
        };
        let tip = later.admit(&mut store).unwrap();
        // The panel observes both inputs, so they have to be there.
        let g = Graph::open(&store, tip).unwrap();
        if g.get(1).is_err() || g.get(2).is_err() {
            continue;
        }
        let asked = requalify_at(&mut store, &world.receipt, tip, HISTORY, &panel(TICKS));
        let asked = match asked {
            Ok(asked) => asked,
            Err(Refusal::Displaced(_) | Refusal::Misfit(_) | Refusal::Contract(_)) => {
                counts[2] += 1;
                continue;
            }
            Err(other) => panic!("{edits:?} {other:?}"),
        };
        // An edit of what was replaced can do nothing here and something there.
        let is_apart = edits.iter().all(|edit| match edit {
            Edit::PutNode(id, _) | Edit::RemoveNode(id) => ![3, 4, 7].contains(id),
            Edit::SetRow(id, _) => !(3..8).contains(id),
            _ => false,
        });
        let without = asked.check.without;
        if is_apart {
            let mut fresh = Store::new();
            let wanted = commit(&fresh, &[], &sheet()).unwrap();
            let wanted = wanted.admit(&mut fresh).unwrap();
            let wanted = commit(&fresh, &[wanted], &edits).unwrap();
            let wanted = wanted.admit(&mut fresh).unwrap();
            let state = |store: &Store<'_>, commit| Graph::open(store, commit).unwrap().state();
            assert_eq!(state(&store, without), state(&fresh, wanted), "{edits:?}");
            apart += 1;
        }
        if asked.with.part.boundary.outputs.is_empty() {
            // Nothing reads it any more, so there was nothing to run.
            let nothing = Verdict::Insufficient(Gap::Nothing.to_string());
            assert_eq!(asked.check.verdict, nothing);
            continue;
        }
        // Everything outside, and what is read from the region.
        let results = |commit, part: &Part| -> Vec<Vec<Option<i64>>> {
            let g = Graph::open(&store, commit).unwrap();
            let mut s = Session::new(Sheet, &g, panel(TICKS).options).unwrap();
            let outside = g.nodes().unwrap().into_iter().map(|n| n.id);
            let outside = outside.filter(|id| !part.region.contains(id));
            let read = part.boundary.outputs.iter().map(|e| e.target);
            let ids: Vec<Id> = outside.chain(read).collect();
            let ticks = TICKS.iter().zip(0..);
            let rows = ticks.map(|((a, b), tick)| {
                s.observe(&g, [(1, *a), (2, *b)]).unwrap();
                ids.iter().map(|id| s.value(tick, *id).copied()).collect()
            });
            rows.collect()
        };
        let is_equal = results(without, &asked.without.part) == results(tip, &asked.with.part);
        assert_eq!(asked.check.verdict == Verdict::Rejected, !is_equal);
        counts[usize::from(is_equal)] += 1;
    }
    assert!(
        counts.iter().all(|n| *n > 50) && apart > 300,
        "{counts:?} {apart}"
    );
}
/// A store that has lost a part of the history cannot say whether the replacement still
/// holds. That is not the same as that it never was there.
#[test]
fn a_replacement_is_not_displaced_because_an_object_is_lost() {
    let mut world = World::new(&[3], &twice());
    let first = commit(&Store::new(), &[], &sheet()).unwrap();
    let mut store = Store::new();
    let mut segments = vec![first.segment().pin()];
    let mut bytes = vec![first.segment().bytes().to_vec()];
    first.admit(&mut store).unwrap();
    let later = [node(8, cell::SUM), row(8, &[(30, 5)])];
    let middle = [node(20, cell::SUM), row(20, &[(31, 5)])];
    let unnamed = world.edit(&middle);
    world.edit(&later);
    for (parent, edits) in [
        (world.root, &twice()[..]),
        (world.receipt.candidate, &middle[..]),
        (unnamed, &later[..]),
    ] {
        let next = commit(&store, &[parent], edits).unwrap();
        segments.push(next.segment().pin());
        bytes.push(next.segment().bytes().to_vec());
        next.admit(&mut store).unwrap();
    }
    let ask = |lost: Option<usize>| {
        let mut store = Store::new();
        for i in (0..segments.len()).filter(|i| Some(*i) != lost) {
            store
                .attach(bytes[i].clone(), segments[i], Verify::Now)
                .unwrap();
        }
        requalify_at(
            &mut store,
            &world.receipt,
            world.tip,
            HISTORY,
            &panel(TICKS),
        )
    };
    assert_eq!(ask(None).unwrap().check.verdict, Verdict::Accepted);
    for lost in 0..segments.len() {
        match ask(Some(lost)) {
            Err(Refusal::Failed(Failure::Graph(Error::Incomplete))) => {}
            // The one that neither the receipt nor the caller names is never asked for.
            Err(Refusal::Failed(Failure::Graph(Error::Missing))) => assert_ne!(lost, 2),
            other => panic!("{lost}: {other:?}"),
        }
    }
}
